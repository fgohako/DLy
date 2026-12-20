use crate::error::{DlyError, DlyResult};
use crate::paths::{unique_output_path, MediaKind};
use crate::process::{configure_background_command, kill_process_tree};
use image::imageops::FilterType;
use image::DynamicImage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::watch;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConversionTarget {
    #[default]
    Native,
    Gif,
    Mp4,
    Mp4H264,
    Mkv,
    Webm,
    Mp3,
    M4a,
    Opus,
    Flac,
    Wav,
    Png,
    Jpg,
}

impl ConversionTarget {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "gif" => Self::Gif,
            "mp4" => Self::Mp4,
            "mp4_h264" | "mp4h264" | "h264" => Self::Mp4H264,
            "mkv" => Self::Mkv,
            "webm" => Self::Webm,
            "mp3" => Self::Mp3,
            "m4a" => Self::M4a,
            "opus" => Self::Opus,
            "flac" => Self::Flac,
            "wav" => Self::Wav,
            "png" => Self::Png,
            "jpg" | "jpeg" => Self::Jpg,
            _ => Self::Native,
        }
    }

    pub fn as_str(&self) -> Option<&'static str> {
        match self {
            Self::Native => None,
            Self::Gif => Some("gif"),
            Self::Mp4 => Some("mp4"),
            Self::Mp4H264 => Some("mp4H264"),
            Self::Mkv => Some("mkv"),
            Self::Webm => Some("webm"),
            Self::Mp3 => Some("mp3"),
            Self::M4a => Some("m4a"),
            Self::Opus => Some("opus"),
            Self::Flac => Some("flac"),
            Self::Wav => Some("wav"),
            Self::Png => Some("png"),
            Self::Jpg => Some("jpg"),
        }
    }

    pub fn target_ext(&self) -> Option<&'static str> {
        match self {
            Self::Mp4H264 => Some("mp4"),
            other => other.as_str(),
        }
    }

    pub fn output_media_kind(&self, original: MediaKind) -> MediaKind {
        match self {
            Self::Native => original,
            Self::Gif => MediaKind::Gif,
            Self::Mp4 | Self::Mp4H264 | Self::Mkv | Self::Webm => MediaKind::Video,
            Self::Mp3 | Self::M4a | Self::Opus | Self::Flac | Self::Wav => MediaKind::Audio,
            Self::Png | Self::Jpg => MediaKind::Image,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaProbeInfo {
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_secs: Option<f64>,
}

fn same_target_extension(input_path: &Path, target: ConversionTarget) -> bool {
    let Some(ext) = input_path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
    else {
        return false;
    };
    match target {
        ConversionTarget::Native => true,
        ConversionTarget::Gif => ext == "gif",
        ConversionTarget::Mp4 => ext == "mp4",
        ConversionTarget::Mp4H264 => false,
        ConversionTarget::Mkv => ext == "mkv",
        ConversionTarget::Webm => ext == "webm",
        ConversionTarget::Mp3 => ext == "mp3",
        ConversionTarget::M4a => ext == "m4a",
        ConversionTarget::Opus => ext == "opus",
        ConversionTarget::Flac => ext == "flac",
        ConversionTarget::Wav => ext == "wav",
        ConversionTarget::Png => ext == "png",
        ConversionTarget::Jpg => ext == "jpg" || ext == "jpeg",
    }
}

fn require_ffmpeg(ffmpeg_path: Option<&Path>, action: &str) -> DlyResult<PathBuf> {
    ffmpeg_path
        .map(Path::to_path_buf)
        .ok_or_else(|| DlyError::BinaryMissing {
            tool: String::from("ffmpeg"),
            reason: format!("ffmpeg is required for {action}"),
        })
}

async fn run_ffmpeg_cancellable<P>(
    ffmpeg_path: &Path,
    args: &[String],
    on_pid: &mut Option<P>,
    cancel_rx: &mut watch::Receiver<bool>,
) -> DlyResult<()>
where
    P: FnMut(u32) + Send,
{
    if *cancel_rx.borrow() {
        return Err(DlyError::Cancelled);
    }

    let mut cmd = Command::new(ffmpeg_path);
    cmd.arg("-nostdin")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_background_command(&mut cmd);

    let mut child = cmd.spawn()?;
    let pid = child.id();
    if let (Some(p), Some(cb)) = (pid, on_pid.as_mut()) {
        cb(p);
    }

    let stderr_handle = child.stderr.take().map(|err| {
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            let mut buf = Vec::new();
            let mut reader = err;
            let _ = reader.read_to_end(&mut buf).await;
            String::from_utf8_lossy(&buf).into_owned()
        })
    });

    let status = tokio::select! {
        res = child.wait() => res?,
        _ = cancel_rx.changed() => {
            if *cancel_rx.borrow() {
                if let Some(p) = pid {
                    kill_process_tree(p).await;
                }
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err(DlyError::Cancelled);
            }
            child.wait().await?
        }
    };

    if !status.success() {
        let stderr = match stderr_handle {
            Some(h) => h.await.unwrap_or_default(),
            None => String::new(),
        };
        let snippet: String = stderr.trim().chars().take(350).collect();
        return Err(DlyError::Extraction(if snippet.is_empty() {
            format!("ffmpeg exited with status {status}")
        } else {
            format!("ffmpeg failed: {snippet}")
        }));
    }

    Ok(())
}

pub async fn convert_media_file<P>(
    input_path: &Path,
    target: ConversionTarget,
    ffmpeg_path: Option<&Path>,
    mut on_pid: P,
    mut cancel_rx: watch::Receiver<bool>,
) -> DlyResult<PathBuf>
where
    P: FnMut(u32) + Send,
{
    if target == ConversionTarget::Native || same_target_extension(input_path, target) {
        return Ok(input_path.to_path_buf());
    }

    let target_ext = target
        .target_ext()
        .expect("non-Native ConversionTarget always has target extension");
    let parent = input_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("download");
    let staged_path = parent.join(format!(".dly-conv-{}.{target_ext}", Uuid::new_v4()));

    let mut pid_cb = Some(&mut on_pid);
    let conv_result: DlyResult<()> = match target {
        ConversionTarget::Native => Ok(()),
        ConversionTarget::Png | ConversionTarget::Jpg => {
            let src = input_path.to_path_buf();
            let dst = staged_path.clone();
            let rust_img_res = tokio::task::spawn_blocking(move || -> DlyResult<()> {
                let img = image::open(&src)
                    .map_err(|e| DlyError::Extraction(format!("image decode failed: {e}")))?;
                match target {
                    ConversionTarget::Png => img
                        .save_with_format(&dst, image::ImageFormat::Png)
                        .map_err(|e| DlyError::Extraction(format!("png encode failed: {e}"))),
                    ConversionTarget::Jpg => DynamicImage::ImageRgb8(img.to_rgb8())
                        .save_with_format(&dst, image::ImageFormat::Jpeg)
                        .map_err(|e| DlyError::Extraction(format!("jpeg encode failed: {e}"))),
                    _ => unreachable!(),
                }
            })
            .await
            .map_err(|e| DlyError::Extraction(format!("image worker panicked: {e}")))?;

            if rust_img_res.is_ok() {
                Ok(())
            } else if let Some(ff) = ffmpeg_path {
                let _ = tokio::fs::remove_file(&staged_path).await;
                let args = vec![
                    String::from("-y"),
                    String::from("-i"),
                    input_path.to_string_lossy().into_owned(),
                    String::from("-frames:v"),
                    String::from("1"),
                    staged_path.to_string_lossy().into_owned(),
                ];
                run_ffmpeg_cancellable(ff, &args, &mut pid_cb, &mut cancel_rx).await
            } else {
                rust_img_res
            }
        }
        ConversionTarget::Gif => {
            let ff = require_ffmpeg(ffmpeg_path, "2-pass GIF conversion")?;
            let palette_dir = tempfile::tempdir()?;
            let palette_path = palette_dir.path().join("palette.png");
            let in_str = input_path.to_string_lossy().into_owned();
            let pal_str = palette_path.to_string_lossy().into_owned();
            let out_str = staged_path.to_string_lossy().into_owned();

            let pass1 = vec![
                String::from("-y"),
                String::from("-i"),
                in_str.clone(),
                String::from("-vf"),
                String::from(
                    "fps=15,scale='min(640,iw)':-1:flags=lanczos,palettegen=stats_mode=diff",
                ),
                pal_str.clone(),
            ];
            run_ffmpeg_cancellable(&ff, &pass1, &mut pid_cb, &mut cancel_rx).await?;

            let pass2 = vec![
                String::from("-y"),
                String::from("-i"),
                in_str,
                String::from("-i"),
                pal_str,
                String::from("-lavfi"),
                String::from("fps=15,scale='min(640,iw)':-1:flags=lanczos [x]; [x][1:v] paletteuse=dither=bayer:bayer_scale=5"),
                out_str,
            ];
            run_ffmpeg_cancellable(&ff, &pass2, &mut pid_cb, &mut cancel_rx).await
        }
        ConversionTarget::Mp4 => {
            let ff = require_ffmpeg(ffmpeg_path, "MP4 conversion/remux")?;
            let in_str = input_path.to_string_lossy().into_owned();
            let out_str = staged_path.to_string_lossy().into_owned();
            let remux_args = vec![
                String::from("-y"),
                String::from("-i"),
                in_str.clone(),
                String::from("-c"),
                String::from("copy"),
                String::from("-movflags"),
                String::from("+faststart"),
                out_str.clone(),
            ];
            let remux = run_ffmpeg_cancellable(&ff, &remux_args, &mut pid_cb, &mut cancel_rx).await;
            if remux.is_ok() {
                Ok(())
            } else if matches!(remux, Err(DlyError::Cancelled)) {
                remux
            } else {
                let _ = tokio::fs::remove_file(&staged_path).await;
                let transcode_args = vec![
                    String::from("-y"),
                    String::from("-i"),
                    in_str,
                    String::from("-c:v"),
                    String::from("libx264"),
                    String::from("-preset"),
                    String::from("veryfast"),
                    String::from("-crf"),
                    String::from("22"),
                    String::from("-c:a"),
                    String::from("aac"),
                    String::from("-b:a"),
                    String::from("192k"),
                    String::from("-movflags"),
                    String::from("+faststart"),
                    out_str,
                ];
                run_ffmpeg_cancellable(&ff, &transcode_args, &mut pid_cb, &mut cancel_rx).await
            }
        }
        ConversionTarget::Mp4H264 => {
            let ff = require_ffmpeg(ffmpeg_path, "H.264 MP4 transcoding")?;
            let transcode_args = vec![
                String::from("-y"),
                String::from("-i"),
                input_path.to_string_lossy().into_owned(),
                String::from("-c:v"),
                String::from("libx264"),
                String::from("-preset"),
                String::from("veryfast"),
                String::from("-crf"),
                String::from("22"),
                String::from("-pix_fmt"),
                String::from("yuv420p"),
                String::from("-c:a"),
                String::from("aac"),
                String::from("-b:a"),
                String::from("192k"),
                String::from("-movflags"),
                String::from("+faststart"),
                staged_path.to_string_lossy().into_owned(),
            ];
            run_ffmpeg_cancellable(&ff, &transcode_args, &mut pid_cb, &mut cancel_rx).await
        }
        ConversionTarget::Mkv => {
            let ff = require_ffmpeg(ffmpeg_path, "MKV remux")?;
            let in_str = input_path.to_string_lossy().into_owned();
            let out_str = staged_path.to_string_lossy().into_owned();
            let remux_args = vec![
                String::from("-y"),
                String::from("-i"),
                in_str.clone(),
                String::from("-c"),
                String::from("copy"),
                out_str.clone(),
            ];
            let remux = run_ffmpeg_cancellable(&ff, &remux_args, &mut pid_cb, &mut cancel_rx).await;
            if remux.is_ok() || matches!(remux, Err(DlyError::Cancelled)) {
                remux
            } else {
                let _ = tokio::fs::remove_file(&staged_path).await;
                let args = vec![
                    String::from("-y"),
                    String::from("-i"),
                    in_str,
                    String::from("-c:v"),
                    String::from("libx264"),
                    String::from("-preset"),
                    String::from("veryfast"),
                    String::from("-crf"),
                    String::from("21"),
                    String::from("-c:a"),
                    String::from("aac"),
                    out_str,
                ];
                run_ffmpeg_cancellable(&ff, &args, &mut pid_cb, &mut cancel_rx).await
            }
        }
        ConversionTarget::Webm => {
            let ff = require_ffmpeg(ffmpeg_path, "WebM transcoding")?;
            let args = vec![
                String::from("-y"),
                String::from("-i"),
                input_path.to_string_lossy().into_owned(),
                String::from("-c:v"),
                String::from("libvpx-vp9"),
                String::from("-crf"),
                String::from("32"),
                String::from("-b:v"),
                String::from("0"),
                String::from("-c:a"),
                String::from("libopus"),
                String::from("-b:a"),
                String::from("128k"),
                staged_path.to_string_lossy().into_owned(),
            ];
            run_ffmpeg_cancellable(&ff, &args, &mut pid_cb, &mut cancel_rx).await
        }
        ConversionTarget::Mp3
        | ConversionTarget::M4a
        | ConversionTarget::Opus
        | ConversionTarget::Flac
        | ConversionTarget::Wav => {
            let ff = require_ffmpeg(ffmpeg_path, "audio extraction")?;
            let in_str = input_path.to_string_lossy().into_owned();
            let out_str = staged_path.to_string_lossy().into_owned();
            let mut args = vec![
                String::from("-y"),
                String::from("-i"),
                in_str,
                String::from("-vn"),
            ];
            match target {
                ConversionTarget::Mp3 => {
                    args.extend([
                        String::from("-c:a"),
                        String::from("libmp3lame"),
                        String::from("-b:a"),
                        String::from("320k"),
                    ]);
                }
                ConversionTarget::M4a => {
                    args.extend([
                        String::from("-c:a"),
                        String::from("aac"),
                        String::from("-b:a"),
                        String::from("192k"),
                    ]);
                }
                ConversionTarget::Opus => {
                    args.extend([
                        String::from("-c:a"),
                        String::from("libopus"),
                        String::from("-b:a"),
                        String::from("128k"),
                    ]);
                }
                ConversionTarget::Flac => {
                    args.extend([String::from("-c:a"), String::from("flac")]);
                }
                ConversionTarget::Wav => {
                    args.extend([String::from("-c:a"), String::from("pcm_s16le")]);
                }
                _ => unreachable!(),
            }
            args.push(out_str);
            run_ffmpeg_cancellable(&ff, &args, &mut pid_cb, &mut cancel_rx).await
        }
    };

    if let Err(err) = conv_result {
        let _ = tokio::fs::remove_file(&staged_path).await;
        return Err(err);
    }

    let size = tokio::fs::metadata(&staged_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if size == 0 {
        let _ = tokio::fs::remove_file(&staged_path).await;
        return Err(DlyError::Extraction(format!(
            "Conversion produced an empty {target_ext} file"
        )));
    }

    let final_path = unique_output_path(parent, stem, Some(target_ext));
    if let Err(err) = tokio::fs::rename(&staged_path, &final_path).await {
        let _ = tokio::fs::remove_file(&staged_path).await;
        return Err(DlyError::Io(err));
    }

    let _ = tokio::fs::remove_file(input_path).await;
    Ok(final_path)
}

pub async fn probe_media_info(
    path: &Path,
    kind: MediaKind,
    ffprobe_path: Option<&Path>,
) -> MediaProbeInfo {
    if kind == MediaKind::Image {
        let p = path.to_path_buf();
        if let Ok(Ok((w, h))) =
            tokio::task::spawn_blocking(move || image::image_dimensions(&p)).await
        {
            return MediaProbeInfo {
                width: Some(i64::from(w)),
                height: Some(i64::from(h)),
                duration_secs: None,
            };
        }
    }

    let Some(ffprobe) = ffprobe_path else {
        return MediaProbeInfo::default();
    };

    let mut cmd = Command::new(ffprobe);
    cmd.args([
        "-v",
        "quiet",
        "-print_format",
        "json",
        "-show_streams",
        "-show_format",
    ])
    .arg(path)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    configure_background_command(&mut cmd);

    let Ok(Ok(output)) = tokio::time::timeout(Duration::from_secs(3), cmd.output()).await else {
        return MediaProbeInfo::default();
    };
    if !output.status.success() {
        return MediaProbeInfo::default();
    }

    let Ok(val) = serde_json::from_slice::<Value>(&output.stdout) else {
        return MediaProbeInfo::default();
    };

    let mut info = MediaProbeInfo::default();
    if let Some(streams) = val.get("streams").and_then(|s| s.as_array()) {
        for s in streams {
            if let (Some(w), Some(h)) = (
                s.get("width").and_then(|v| v.as_i64()),
                s.get("height").and_then(|v| v.as_i64()),
            ) {
                if w > 0 && h > 0 {
                    info.width = Some(w);
                    info.height = Some(h);
                    break;
                }
            }
        }
    }
    if let Some(dur_str) = val
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|d| d.as_str())
    {
        if let Ok(secs) = dur_str.parse::<f64>() {
            if secs.is_finite() && secs >= 0.0 {
                info.duration_secs = Some(secs);
            }
        }
    }
    info
}

/// Generates and caches a static JPEG thumbnail (<= 480px) at `<thumbs_dir>/<item_id>.jpg`.
pub async fn generate_thumbnail(
    source_path: &Path,
    kind: MediaKind,
    thumbs_dir: &Path,
    item_id: &str,
    ffmpeg_path: Option<&Path>,
) -> DlyResult<Option<PathBuf>> {
    if kind == MediaKind::Audio {
        return Ok(None);
    }
    if source_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"))
    {
        return Ok(None);
    }

    tokio::fs::create_dir_all(thumbs_dir).await?;
    let thumb_path = thumbs_dir.join(format!("{item_id}.jpg"));

    if kind == MediaKind::Image {
        let src = source_path.to_path_buf();
        let dst = thumb_path.clone();
        let img_res = tokio::task::spawn_blocking(move || -> DlyResult<()> {
            let img = image::open(&src)
                .map_err(|e| DlyError::Extraction(format!("thumbnail decode failed: {e}")))?;
            let resized = img.resize(480, 480, FilterType::Triangle);
            DynamicImage::ImageRgb8(resized.to_rgb8())
                .save_with_format(&dst, image::ImageFormat::Jpeg)
                .map_err(|e| DlyError::Extraction(format!("thumbnail encode failed: {e}")))
        })
        .await
        .map_err(|e| DlyError::Extraction(format!("thumbnail worker panicked: {e}")))?;

        if img_res.is_ok() && thumb_path.is_file() {
            return Ok(Some(thumb_path));
        }
        let _ = tokio::fs::remove_file(&thumb_path).await;
    }

    let Some(ff) = ffmpeg_path else {
        return Ok(None);
    };

    for seek in ["00:00:01", "0"] {
        let args = vec![
            String::from("-y"),
            String::from("-ss"),
            String::from(seek),
            String::from("-i"),
            source_path.to_string_lossy().into_owned(),
            String::from("-frames:v"),
            String::from("1"),
            String::from("-vf"),
            String::from("scale='min(480,iw)':-2"),
            String::from("-q:v"),
            String::from("4"),
            thumb_path.to_string_lossy().into_owned(),
        ];

        let mut cmd = Command::new(ff);
        cmd.arg("-nostdin")
            .arg("-hide_banner")
            .arg("-loglevel")
            .arg("error")
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        configure_background_command(&mut cmd);

        if let Ok(Ok(status)) = tokio::time::timeout(Duration::from_secs(10), cmd.status()).await {
            if status.success() {
                if let Ok(meta) = tokio::fs::metadata(&thumb_path).await {
                    if meta.len() > 0 {
                        return Ok(Some(thumb_path));
                    }
                }
            }
        }
        let _ = tokio::fs::remove_file(&thumb_path).await;
    }

    Ok(None)
}

pub async fn capture_video_frame(
    video_path: &Path,
    timestamp_secs: f64,
    output_path: &Path,
    ffmpeg_path: Option<&Path>,
) -> DlyResult<PathBuf> {
    let ff = require_ffmpeg(ffmpeg_path, "video frame capture")?;
    if let Some(parent) = output_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let ts = timestamp_secs.max(0.0);
    let ts_arg = format!("{ts:.3}");
    let args = vec![
        String::from("-y"),
        String::from("-ss"),
        ts_arg,
        String::from("-i"),
        video_path.to_string_lossy().into_owned(),
        String::from("-frames:v"),
        String::from("1"),
        output_path.to_string_lossy().into_owned(),
    ];
    let (_tx, mut rx) = watch::channel(false);
    let mut no_pid: Option<fn(u32)> = None;
    run_ffmpeg_cancellable(&ff, &args, &mut no_pid, &mut rx).await?;
    Ok(output_path.to_path_buf())
}

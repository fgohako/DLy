// Prevents an additional console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use dly_lib::native::{
    execute_headless_download, ipc_endpoint_path, parse_dly_deep_link, run_headless_worker_stdio,
    run_native_host_stdio, send_ipc_message, NativeAction, NativeMessage,
};
use dly_lib::paths::resolve_app_data_dir;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|a| a == "--native-host") {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to start Tokio runtime for native host");
        let app_data_dir = resolve_app_data_dir().expect("could not resolve app data dir");
        let exe = std::env::current_exe().expect("could not resolve current exe path");
        if let Err(err) = rt.block_on(run_native_host_stdio(&app_data_dir, &exe)) {
            eprintln!("DLy native host error: {err}");
            std::process::exit(1);
        }
        return;
    }

    if args.iter().any(|a| a == "--headless-worker") {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to start Tokio runtime for headless worker");
        let app_data_dir = resolve_app_data_dir().expect("could not resolve app data dir");
        if let Err(err) = rt.block_on(run_headless_worker_stdio(&app_data_dir)) {
            eprintln!("DLy headless worker error: {err}");
            std::process::exit(1);
        }
        return;
    }

    let mut initial_inspect_urls: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--inspect" {
            if let Some(next_url) = args.get(i + 1) {
                if try_forward_inspect_to_running_gui(next_url) {
                    return;
                }
                initial_inspect_urls.push(next_url.clone());
                i += 2;
                continue;
            }
        } else if arg.starts_with("dly://") {
            if let Ok(msg) = parse_dly_deep_link(arg) {
                match msg.action {
                    NativeAction::Download => {
                        let app_data_dir =
                            resolve_app_data_dir().expect("could not resolve app data dir");
                        let endpoint = ipc_endpoint_path(&app_data_dir);
                        let rt = tokio::runtime::Builder::new_multi_thread()
                            .enable_all()
                            .build()
                            .expect("failed to start Tokio runtime");
                        let res = rt.block_on(async {
                            if let Ok(resp) = send_ipc_message(&endpoint, &msg).await {
                                if resp.ok {
                                    return Ok(());
                                }
                            }
                            execute_headless_download(&app_data_dir, msg, true)
                                .await
                                .map(|_| ())
                        });
                        if let Err(err) = res {
                            eprintln!("DLy deep-link download error: {err}");
                            std::process::exit(1);
                        }
                        return;
                    }
                    NativeAction::Inspect => {
                        if let Some(url) = msg.url {
                            if try_forward_inspect_to_running_gui(&url) {
                                return;
                            }
                            initial_inspect_urls.push(url);
                        }
                    }
                    _ => {}
                }
            }
        }
        i += 1;
    }

    dly_lib::run_with_initial_urls(initial_inspect_urls);
}

fn try_forward_inspect_to_running_gui(url: &str) -> bool {
    let Ok(app_data_dir) = resolve_app_data_dir() else {
        return false;
    };
    let endpoint = ipc_endpoint_path(&app_data_dir);
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return false;
    };
    let msg = NativeMessage {
        action: NativeAction::Inspect,
        url: Some(url.to_string()),
        title: None,
        media_kind: None,
        format_id: None,
        convert_to: None,
        headers: None,
        cookie_header: None,
    };
    rt.block_on(send_ipc_message(&endpoint, &msg))
        .is_ok_and(|r| r.ok)
}

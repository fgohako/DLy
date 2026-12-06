import { conversionLabel, formatOptionLabel } from "../lib/format";
import type { ConversionTarget, FormatOption } from "../types/download";

interface FormatPickerProps {
  formats: FormatOption[];
  selectedFormatId: string;
  onFormatChange: (formatId: string) => void;
  convertTo: ConversionTarget;
  onConvertToChange: (target: ConversionTarget) => void;
  isCollection: boolean;
  galleryFolder: string;
  onGalleryFolderChange: (value: string) => void;
}

const CONVERSION_TARGETS: ConversionTarget[] = [
  "native",
  "mp4",
  "gif",
  "mp3",
  "m4a",
  "opus",
  "png",
  "jpg",
];

export function FormatPicker({
  formats,
  selectedFormatId,
  onFormatChange,
  convertTo,
  onConvertToChange,
  isCollection,
  galleryFolder,
  onGalleryFolderChange,
}: FormatPickerProps) {
  return (
    <div className="format-bar">
      <label className="field-label format-bar-field">
        <span>Quality / Stream</span>
        <select
          className="select"
          value={selectedFormatId}
          onChange={(e) => onFormatChange(e.target.value)}
          disabled={formats.length === 0}
        >
          <option value="">Best native quality</option>
          {formats.map((fmt) => (
            <option key={fmt.formatId} value={fmt.formatId}>
              {formatOptionLabel(fmt)}
            </option>
          ))}
        </select>
      </label>

      <label className="field-label format-bar-field">
        <span>Output Conversion</span>
        <select
          className="select"
          value={convertTo}
          onChange={(e) => onConvertToChange(e.target.value as ConversionTarget)}
        >
          {CONVERSION_TARGETS.map((target) => (
            <option key={target} value={target}>
              {conversionLabel(target)}
            </option>
          ))}
        </select>
      </label>

      {isCollection && (
        <label className="field-label format-bar-field">
          <span>Collection Folder Name</span>
          <input
            type="text"
            className="input"
            placeholder="Subfolder name"
            value={galleryFolder}
            onChange={(e) => onGalleryFolderChange(e.target.value)}
          />
        </label>
      )}
    </div>
  );
}

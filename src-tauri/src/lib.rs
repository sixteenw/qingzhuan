use serde::Serialize;
use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
  time::{SystemTime, UNIX_EPOCH},
};
use tauri::Emitter;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickedImageFile {
  path: String,
  name: String,
  size: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickedVideoFile {
  path: String,
  name: String,
  size: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VideoBatchCompressionResult {
  directory_path: String,
  saved_count: usize,
  file_names: Vec<String>,
  failures: Vec<String>,
  codec_label: String,
  quality_label: String,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct VideoBatchProgressPayload {
  current_index: usize,
  total_count: usize,
  current_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VideoCompressionResult {
  output_path: String,
  output_name: String,
  original_size: u64,
  output_size: u64,
  engine: String,
  codec_label: String,
  quality_label: String,
  preset_label: String,
  used_fallback: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedFileResult {
  path: String,
  file_name: String,
  size: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedBatchResult {
  directory_path: String,
  saved_count: usize,
  file_names: Vec<String>,
  failures: Vec<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct HeicBatchProgressPayload {
  current_index: usize,
  total_count: usize,
  current_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeEngineStatus {
  available: bool,
  engine: String,
  detail: String,
}

#[derive(Clone, Copy)]
enum VideoCodecMode {
  H264,
  Hevc,
}

impl VideoCodecMode {
  fn from_input(value: &str) -> Result<Self, String> {
    match value.trim().to_ascii_lowercase().as_str() {
      "h264" | "h.264" => Ok(Self::H264),
      "hevc" | "h265" | "h.265" => Ok(Self::Hevc),
      _ => Err("不支持的视频编码模式。".to_string()),
    }
  }

  fn label(&self) -> &'static str {
    match self {
      Self::H264 => "H.264（兼容优先）",
      Self::Hevc => "HEVC（体积优先）",
    }
  }
}

#[derive(Clone, Copy)]
enum VideoQualityMode {
  High,
  Balanced,
  Smaller,
}

impl VideoQualityMode {
  fn from_input(value: &str) -> Result<Self, String> {
    match value.trim().to_ascii_lowercase().as_str() {
      "high" => Ok(Self::High),
      "balanced" | "standard" => Ok(Self::Balanced),
      "smaller" | "small" | "compact" => Ok(Self::Smaller),
      _ => Err("不支持的压缩质量选项。".to_string()),
    }
  }

  fn label(&self) -> &'static str {
    match self {
      Self::High => "高质量",
      Self::Balanced => "标准",
      Self::Smaller => "更小体积",
    }
  }
}

#[derive(Clone, Copy)]
struct VideoPresetAttempt {
  preset: &'static str,
  multi_pass: bool,
  preset_label: &'static str,
}

fn run_command(program: &str, args: &[&str]) -> Result<std::process::Output, String> {
  Command::new(program)
    .args(args)
    .output()
    .map_err(|err| match err.kind() {
      std::io::ErrorKind::NotFound => format!("未检测到系统命令 {program}。"),
      _ => format!("无法启动 {program}: {err}"),
    })
}

fn file_name_string(path: &Path) -> String {
  path.file_name()
    .and_then(|name| name.to_str())
    .unwrap_or("video.mp4")
    .to_string()
}

fn default_output_path(input_path: &Path) -> PathBuf {
  let parent = input_path.parent().unwrap_or_else(|| Path::new("."));
  let stem = input_path
    .file_stem()
    .and_then(|stem| stem.to_str())
    .unwrap_or("video");
  let ext = "mp4";

  let initial = parent.join(format!("{stem}_compressed.{ext}"));
  if !initial.exists() {
    return initial;
  }

  for index in 2..1000 {
    let candidate = parent.join(format!("{stem}_compressed_{index}.{ext}"));
    if !candidate.exists() {
      return candidate;
    }
  }

  parent.join(format!("{stem}_compressed_final.{ext}"))
}

fn default_output_file_name(input_path: &Path) -> String {
  file_name_string(&default_output_path(input_path))
}

fn default_directory_for_source(source_path: &Path) -> PathBuf {
  source_path
    .parent()
    .map(Path::to_path_buf)
    .unwrap_or_else(|| PathBuf::from("."))
}

fn sanitize_file_name(name: &str) -> String {
  let sanitized = name
    .chars()
    .map(|ch| match ch {
      '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
      _ => ch,
    })
    .collect::<String>()
    .trim()
    .to_string();

  if sanitized.is_empty() {
    "export.jpg".to_string()
  } else {
    sanitized
  }
}

fn ensure_jpg_name(name: &str) -> String {
  let sanitized = sanitize_file_name(name);
  let path = Path::new(&sanitized);
  let stem = path
    .file_stem()
    .and_then(|value| value.to_str())
    .unwrap_or("export");
  format!("{stem}.jpg")
}

fn has_jpg_extension(path: &Path) -> bool {
  path
    .extension()
    .and_then(|value| value.to_str())
    .map(|value| matches!(value.to_ascii_lowercase().as_str(), "jpg" | "jpeg"))
    .unwrap_or(false)
}

fn ensure_jpg_output_path(path: PathBuf) -> PathBuf {
  if has_jpg_extension(&path) {
    path
  } else {
    let mut output = path;
    output.set_extension("jpg");
    output
  }
}

fn has_mp4_extension(path: &Path) -> bool {
  path
    .extension()
    .and_then(|value| value.to_str())
    .map(|value| value.eq_ignore_ascii_case("mp4"))
    .unwrap_or(false)
}

fn ensure_mp4_output_path(path: PathBuf) -> PathBuf {
  if has_mp4_extension(&path) {
    path
  } else {
    let mut output = path;
    output.set_extension("mp4");
    output
  }
}

fn unique_path_in_directory(directory: &Path, file_name: &str) -> PathBuf {
  let candidate = directory.join(file_name);
  if !candidate.exists() {
    return candidate;
  }

  let stem = Path::new(file_name)
    .file_stem()
    .and_then(|value| value.to_str())
    .unwrap_or("export");
  let extension = Path::new(file_name)
    .extension()
    .and_then(|value| value.to_str())
    .unwrap_or("");

  for index in 2..1000 {
    let candidate_name = if extension.is_empty() {
      format!("{stem}_{index}")
    } else {
      format!("{stem}_{index}.{extension}")
    };
    let candidate = directory.join(candidate_name);
    if !candidate.exists() {
      return candidate;
    }
  }

  directory.join(file_name)
}

fn ensure_path_exists(path: &Path, message: &str) -> Result<(), String> {
  if path.exists() {
    Ok(())
  } else {
    Err(message.to_string())
  }
}

fn detect_video_engine() -> Result<RuntimeEngineStatus, String> {
  #[cfg(target_os = "macos")]
  {
    let output = run_command("avconvert", &["--help"])?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let help_text = if stderr.trim().is_empty() { &stdout } else { &stderr };

    if !help_text.contains("Supported presets:") && !help_text.contains("usage: avconvert") {
      let message = if !stderr.trim().is_empty() {
        stderr.trim()
      } else if !stdout.trim().is_empty() {
        stdout.trim()
      } else {
        "无法确认 avconvert 是否可用。"
      };
      return Err(format!("系统视频引擎检查失败：{message}"));
    }

    return Ok(RuntimeEngineStatus {
      available: true,
      engine: "Apple AVFoundation".to_string(),
      detail: "使用系统 avconvert 输出 MP4，支持 H.264 与 HEVC".to_string(),
    });
  }

  #[cfg(not(target_os = "macos"))]
  {
    let output = run_command("ffmpeg", &["-version"])?;
    if !output.status.success() {
      let stderr = String::from_utf8_lossy(&output.stderr);
      return Err(format!("ffmpeg 检查失败：{}", stderr.trim()));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    return Ok(RuntimeEngineStatus {
      available: true,
      engine: "ffmpeg".to_string(),
      detail: stdout
        .lines()
        .next()
        .unwrap_or("ffmpeg 已安装")
        .to_string(),
    });
  }
}

fn detect_image_engine() -> Result<RuntimeEngineStatus, String> {
  #[cfg(target_os = "macos")]
  {
    let output = run_command("sips", &["--help"])?;
    if !output.status.success() {
      let stderr = String::from_utf8_lossy(&output.stderr);
      return Err(format!("系统图片引擎检查失败：{}", stderr.trim()));
    }

    return Ok(RuntimeEngineStatus {
      available: true,
      engine: "Apple Image I/O".to_string(),
      detail: "使用系统 sips 转换 HEIC / HEIF 到 JPG".to_string(),
    });
  }

  #[cfg(not(target_os = "macos"))]
  {
    Err("当前仅在 macOS 上启用原生 HEIC 转换。".to_string())
  }
}

fn video_preset_attempts(codec: VideoCodecMode, quality: VideoQualityMode) -> Vec<VideoPresetAttempt> {
  match (codec, quality) {
    (VideoCodecMode::H264, VideoQualityMode::High) => vec![
      VideoPresetAttempt {
        preset: "PresetHighestQuality",
        multi_pass: true,
        preset_label: "Apple H.264 Highest Quality（多次编码）",
      },
      VideoPresetAttempt {
        preset: "PresetHighestQuality",
        multi_pass: false,
        preset_label: "Apple H.264 Highest Quality",
      },
      VideoPresetAttempt {
        preset: "PresetMediumQuality",
        multi_pass: false,
        preset_label: "Apple H.264 Medium Quality",
      },
    ],
    (VideoCodecMode::H264, VideoQualityMode::Balanced) => vec![
      VideoPresetAttempt {
        preset: "PresetHighestQuality",
        multi_pass: false,
        preset_label: "Apple H.264 Highest Quality",
      },
      VideoPresetAttempt {
        preset: "PresetMediumQuality",
        multi_pass: false,
        preset_label: "Apple H.264 Medium Quality",
      },
    ],
    (VideoCodecMode::H264, VideoQualityMode::Smaller) => vec![
      VideoPresetAttempt {
        preset: "PresetMediumQuality",
        multi_pass: false,
        preset_label: "Apple H.264 Medium Quality",
      },
      VideoPresetAttempt {
        preset: "PresetLowQuality",
        multi_pass: false,
        preset_label: "Apple H.264 Low Quality",
      },
    ],
    (VideoCodecMode::Hevc, VideoQualityMode::High) => vec![
      VideoPresetAttempt {
        preset: "PresetHEVCHighestQuality",
        multi_pass: true,
        preset_label: "Apple HEVC Highest Quality（多次编码）",
      },
      VideoPresetAttempt {
        preset: "PresetHEVCHighestQuality",
        multi_pass: false,
        preset_label: "Apple HEVC Highest Quality",
      },
    ],
    (VideoCodecMode::Hevc, VideoQualityMode::Balanced) => vec![
      VideoPresetAttempt {
        preset: "PresetHEVCHighestQuality",
        multi_pass: false,
        preset_label: "Apple HEVC Highest Quality",
      },
    ],
    (VideoCodecMode::Hevc, VideoQualityMode::Smaller) => vec![
      VideoPresetAttempt {
        preset: "PresetHEVCHighestQuality",
        multi_pass: false,
        preset_label: "Apple HEVC Highest Quality",
      },
    ],
  }
}

fn temporary_output_path(output: &Path) -> PathBuf {
  let parent = output.parent().unwrap_or_else(|| Path::new("."));
  let stem = output
    .file_stem()
    .and_then(|value| value.to_str())
    .unwrap_or("video");
  let extension = output
    .extension()
    .and_then(|value| value.to_str())
    .unwrap_or("mp4");
  let nonce = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map(|value| value.as_nanos())
    .unwrap_or(0);
  parent.join(format!(".{stem}.qingzhuan-{nonce}.{extension}"))
}

fn cleanup_temporary_file(path: &Path) {
  if path.exists() {
    let _ = fs::remove_file(path);
  }
}

fn collect_command_message(output: &std::process::Output) -> String {
  let stderr = String::from_utf8_lossy(&output.stderr);
  let stdout = String::from_utf8_lossy(&output.stdout);
  let message = if !stderr.trim().is_empty() {
    stderr.trim()
  } else {
    stdout.trim()
  };
  message
    .lines()
    .map(str::trim)
    .filter(|line| !line.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

fn is_opaque_avconvert_error(message: &str) -> bool {
  let normalized = message.trim().to_ascii_lowercase();
  normalized.is_empty()
    || normalized == "avconvert completed with error:1."
    || normalized.contains("(null)")
    || normalized.contains("the operation could not be completed")
}

fn explain_avconvert_failure(
  codec: VideoCodecMode,
  quality: VideoQualityMode,
  last_error: &str,
  fallback_attempts: usize,
) -> String {
  if is_opaque_avconvert_error(last_error) {
    let fallback_message = if fallback_attempts > 0 {
      format!("已自动回退到更稳的 {} 预设，但仍未完成。", codec.label())
    } else {
      "这次导出没有拿到可用的系统错误详情。".to_string()
    };
    return format!(
      "系统视频压缩未完成。当前模式为 {} / {}。{} 这通常与源视频的编码特性、分辨率、透明通道或输出文件状态有关。请先保持当前编码模式，改用更保守的质量选项后重试。",
      codec.label(),
      quality.label(),
      fallback_message
    );
  }

  if fallback_attempts > 0 {
    format!(
      "系统视频压缩失败：{last_error} 已尝试同编码的更稳预设，但仍未完成导出。"
    )
  } else {
    format!("系统视频压缩失败：{last_error}")
  }
}

fn convert_heic_with_sips(input: &Path, output: &Path) -> Result<(), String> {
  #[cfg(target_os = "macos")]
  {
    let input_string = input.to_string_lossy().into_owned();
    let output_string = output.to_string_lossy().into_owned();
    let output = Command::new("sips")
      .args([
        "-s",
        "format",
        "jpeg",
        "-s",
        "formatOptions",
        "best",
        &input_string,
        "--out",
        &output_string,
      ])
      .output()
      .map_err(|err| format!("无法启动 sips: {err}"))?;

    if output.status.success() {
      return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let message = stderr.trim();
    let fallback = stdout.trim();
    Err(if !message.is_empty() {
      format!("HEIC 转换失败：{message}")
    } else if !fallback.is_empty() {
      format!("HEIC 转换失败：{fallback}")
    } else {
      "HEIC 转换失败。".to_string()
    })
  }

  #[cfg(not(target_os = "macos"))]
  {
    let _ = input;
    let _ = output;
    Err("当前仅在 macOS 上启用原生 HEIC 转换。".to_string())
  }
}

fn compress_video_to_output(
  input: &Path,
  output: &Path,
  codec: VideoCodecMode,
  quality: VideoQualityMode,
) -> Result<VideoCompressionResult, String> {
  ensure_path_exists(input, "输入视频不存在，请重新选择文件。")?;

  let output = ensure_mp4_output_path(output.to_path_buf());
  let output_parent = output.parent().unwrap_or_else(|| Path::new("."));
  if !output_parent.exists() {
    return Err("导出目录不存在，请重新选择保存位置。".to_string());
  }
  if input == output.as_path() {
    return Err("保存位置不能覆盖源视频，请重新选择输出文件。".to_string());
  }

  let input_meta = fs::metadata(input).map_err(|err| format!("无法读取输入文件: {err}"))?;
  let input_path = input.to_string_lossy().into_owned();
  let output_string = output.to_string_lossy().into_owned();

  #[cfg(target_os = "macos")]
  {
    let temp_output = temporary_output_path(&output);
    let temp_output_string = temp_output.to_string_lossy().into_owned();
    let attempts = video_preset_attempts(codec, quality);
    let mut last_error = String::new();

    for (index, attempt) in attempts.iter().enumerate() {
      cleanup_temporary_file(&temp_output);

      let mut args = vec![
        "--source".to_string(),
        input_path.clone(),
        "--output".to_string(),
        temp_output_string.clone(),
        "--preset".to_string(),
        attempt.preset.to_string(),
        "--replace".to_string(),
      ];

      if attempt.multi_pass {
        args.push("--multiPass".to_string());
      }

      let result = Command::new("avconvert")
        .args(args)
        .output()
        .map_err(|err| format!("无法启动 avconvert: {err}"))?;

      if result.status.success() && temp_output.exists() {
        if output.exists() {
          fs::remove_file(&output).map_err(|err| format!("无法替换已有输出文件: {err}"))?;
        }
        fs::rename(&temp_output, &output).map_err(|err| format!("无法写入输出文件: {err}"))?;
        let output_meta = fs::metadata(&output).map_err(|err| format!("无法读取输出文件: {err}"))?;
        return Ok(VideoCompressionResult {
          output_path: output_string,
          output_name: file_name_string(&output),
          original_size: input_meta.len(),
          output_size: output_meta.len(),
          engine: "Apple AVFoundation（avconvert）".to_string(),
          codec_label: codec.label().to_string(),
          quality_label: quality.label().to_string(),
          preset_label: attempt.preset_label.to_string(),
          used_fallback: index > 0,
        });
      }

      last_error = collect_command_message(&result);
      cleanup_temporary_file(&temp_output);
    }

    cleanup_temporary_file(&temp_output);
    return Err(explain_avconvert_failure(
      codec,
      quality,
      &last_error,
      attempts.len().saturating_sub(1),
    ));
  }

  #[cfg(not(target_os = "macos"))]
  {
    let (video_codec, crf) = match (codec, quality) {
      (VideoCodecMode::H264, VideoQualityMode::High) => ("libx264", "20"),
      (VideoCodecMode::H264, VideoQualityMode::Balanced) => ("libx264", "24"),
      (VideoCodecMode::H264, VideoQualityMode::Smaller) => ("libx264", "28"),
      (VideoCodecMode::Hevc, VideoQualityMode::High) => ("libx265", "24"),
      (VideoCodecMode::Hevc, VideoQualityMode::Balanced) => ("libx265", "28"),
      (VideoCodecMode::Hevc, VideoQualityMode::Smaller) => ("libx265", "32"),
    };
    let result = Command::new("ffmpeg")
      .args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-i",
        &input_path,
        "-c:v",
        video_codec,
        "-crf",
        crf,
        "-preset",
        "faster",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-b:a",
        "128k",
        "-movflags",
        "+faststart",
        "-y",
        &output_string,
      ])
      .output()
      .map_err(|err| format!("无法启动 ffmpeg: {err}"))?;

    if !result.status.success() {
      let stderr = String::from_utf8_lossy(&result.stderr);
      let message = stderr.trim();
      return Err(if message.is_empty() {
        "ffmpeg 压缩失败。".to_string()
      } else {
        format!("ffmpeg 压缩失败：{message}")
      });
    }

    let output_meta = fs::metadata(&output).map_err(|err| format!("无法读取输出文件: {err}"))?;
    Ok(VideoCompressionResult {
      output_path: output_string,
      output_name: file_name_string(&output),
      original_size: input_meta.len(),
      output_size: output_meta.len(),
      engine: "ffmpeg".to_string(),
      codec_label: codec.label().to_string(),
      quality_label: quality.label().to_string(),
      preset_label: format!("{video_codec} / CRF {crf}"),
      used_fallback: false,
    })
  }
}

fn compress_video_blocking(
  input_path: String,
  output_path: String,
  codec_mode: String,
  quality_mode: String,
) -> Result<VideoCompressionResult, String> {
  let input = PathBuf::from(&input_path);
  let output = PathBuf::from(&output_path);
  let codec = VideoCodecMode::from_input(&codec_mode)?;
  let quality = VideoQualityMode::from_input(&quality_mode)?;
  compress_video_to_output(&input, &output, codec, quality)
}

fn compress_video_batch_blocking(
  app: tauri::AppHandle,
  input_paths: Vec<String>,
  directory_path: String,
  codec_mode: String,
  quality_mode: String,
) -> Result<VideoBatchCompressionResult, String> {
  let directory = PathBuf::from(&directory_path);
  if !directory.exists() || !directory.is_dir() {
    return Err("导出目录不存在，请重新选择文件夹。".to_string());
  }

  let codec = VideoCodecMode::from_input(&codec_mode)?;
  let quality = VideoQualityMode::from_input(&quality_mode)?;
  let total_count = input_paths.len();
  let mut saved_names = Vec::with_capacity(total_count);
  let mut failures = Vec::new();

  for (index, input_path) in input_paths.into_iter().enumerate() {
    let input = PathBuf::from(&input_path);
    let _ = app.emit(
      "video-batch-progress",
      VideoBatchProgressPayload {
        current_index: index + 1,
        total_count,
        current_name: file_name_string(&input),
      },
    );

    if !input.exists() {
      failures.push(format!("{input_path}（源文件不存在）"));
      continue;
    }

    let output_name = default_output_file_name(&input);
    let output_path = unique_path_in_directory(&directory, &output_name);

    match compress_video_to_output(&input, &output_path, codec, quality) {
      Ok(result) => saved_names.push(result.output_name),
      Err(error) => failures.push(format!("{}（{}）", file_name_string(&input), error)),
    }
  }

  Ok(VideoBatchCompressionResult {
    directory_path: directory.to_string_lossy().into_owned(),
    saved_count: saved_names.len(),
    file_names: saved_names,
    failures,
    codec_label: codec.label().to_string(),
    quality_label: quality.label().to_string(),
  })
}

#[tauri::command]
fn pick_heic_files() -> Result<Vec<PickedImageFile>, String> {
  let files = rfd::FileDialog::new()
    .add_filter("HEIC Image", &["heic", "heif"])
    .pick_files();

  let Some(paths) = files else {
    return Ok(Vec::new());
  };

  paths
    .into_iter()
    .map(|path| {
      let metadata = fs::metadata(&path).map_err(|err| format!("无法读取文件信息: {err}"))?;
      Ok(PickedImageFile {
        path: path.to_string_lossy().into_owned(),
        name: file_name_string(&path),
        size: metadata.len(),
      })
    })
    .collect()
}

#[tauri::command]
fn pick_video_files() -> Result<Vec<PickedVideoFile>, String> {
  let files = rfd::FileDialog::new()
    .add_filter("Video", &["mov", "mp4", "m4v"])
    .pick_files();

  let Some(paths) = files else {
    return Ok(Vec::new());
  };

  paths
    .into_iter()
    .map(|path| {
      let metadata = fs::metadata(&path).map_err(|err| format!("无法读取文件信息: {err}"))?;
      Ok(PickedVideoFile {
        path: path.to_string_lossy().into_owned(),
        name: file_name_string(&path),
        size: metadata.len(),
      })
    })
    .collect()
}

#[tauri::command]
fn pick_video_file() -> Result<Option<PickedVideoFile>, String> {
  let file = rfd::FileDialog::new()
    .add_filter("Video", &["mov", "mp4", "m4v"])
    .pick_file();

  let Some(path) = file else {
    return Ok(None);
  };

  let metadata = fs::metadata(&path).map_err(|err| format!("无法读取文件信息: {err}"))?;

  Ok(Some(PickedVideoFile {
    path: path.to_string_lossy().into_owned(),
    name: file_name_string(&path),
    size: metadata.len(),
  }))
}

#[tauri::command]
fn pick_video_output_path(input_path: String) -> Result<Option<String>, String> {
  let input = PathBuf::from(&input_path);
  if !input.exists() {
    return Err("输入视频不存在，请重新选择文件。".to_string());
  }

  let default_output = default_output_path(&input);
  let default_name = file_name_string(&default_output);
  let directory = default_output
    .parent()
    .map(Path::to_path_buf)
    .unwrap_or_else(|| PathBuf::from("."));

  let selected = rfd::FileDialog::new()
    .add_filter("MP4 Video", &["mp4"])
    .set_directory(directory)
    .set_file_name(&default_name)
    .save_file();

  Ok(selected.map(|path| ensure_mp4_output_path(path).to_string_lossy().into_owned()))
}

#[tauri::command]
fn check_video_engine_available() -> Result<RuntimeEngineStatus, String> {
  detect_video_engine()
}

#[tauri::command]
fn check_image_engine_available() -> Result<RuntimeEngineStatus, String> {
  detect_image_engine()
}

#[tauri::command]
async fn compress_video(
  input_path: String,
  output_path: String,
  codec_mode: String,
  quality_mode: String,
) -> Result<VideoCompressionResult, String> {
  tauri::async_runtime::spawn_blocking(move || {
    compress_video_blocking(input_path, output_path, codec_mode, quality_mode)
  })
    .await
    .map_err(|err| format!("视频压缩任务中断: {err}"))?
}

#[tauri::command]
async fn compress_video_batch(
  app: tauri::AppHandle,
  input_paths: Vec<String>,
  directory_path: String,
  codec_mode: String,
  quality_mode: String,
) -> Result<VideoBatchCompressionResult, String> {
  tauri::async_runtime::spawn_blocking(move || {
    compress_video_batch_blocking(app, input_paths, directory_path, codec_mode, quality_mode)
  })
  .await
  .map_err(|err| format!("批量压缩任务中断: {err}"))?
}

#[tauri::command]
fn pick_image_save_path(default_name: String, source_path: String) -> Result<Option<String>, String> {
  let file_name = ensure_jpg_name(&default_name);
  let source = PathBuf::from(&source_path);
  let directory = default_directory_for_source(&source);
  let selected = rfd::FileDialog::new()
    .add_filter("JPEG Image", &["jpg", "jpeg"])
    .set_directory(directory)
    .set_file_name(&file_name)
    .save_file();

  Ok(selected.map(|path| ensure_jpg_output_path(path).to_string_lossy().into_owned()))
}

#[tauri::command]
fn pick_export_directory(base_path: Option<String>) -> Result<Option<String>, String> {
  let mut dialog = rfd::FileDialog::new();
  if let Some(base_path) = base_path {
    let base = PathBuf::from(base_path);
    dialog = dialog.set_directory(default_directory_for_source(&base));
  }
  let selected = dialog.pick_folder();
  Ok(selected.map(|path| path.to_string_lossy().into_owned()))
}

fn convert_heic_file_blocking(input_path: String, output_path: String) -> Result<SavedFileResult, String> {
  let input = PathBuf::from(&input_path);
  ensure_path_exists(&input, "输入图片不存在，请重新选择文件。")?;
  let output = ensure_jpg_output_path(PathBuf::from(&output_path));
  let file_name = file_name_string(&output);
  if let Some(parent) = output.parent() {
    fs::create_dir_all(parent).map_err(|err| format!("无法创建导出目录: {err}"))?;
  }

  convert_heic_with_sips(&input, &output)?;
  let metadata = fs::metadata(&output).map_err(|err| format!("无法读取导出文件: {err}"))?;

  Ok(SavedFileResult {
    path: output.to_string_lossy().into_owned(),
    file_name,
    size: metadata.len(),
  })
}

fn convert_heic_batch_blocking(
  app: tauri::AppHandle,
  input_paths: Vec<String>,
  directory_path: String,
) -> Result<SavedBatchResult, String> {
  let directory = PathBuf::from(&directory_path);
  if !directory.exists() || !directory.is_dir() {
    return Err("导出目录不存在，请重新选择文件夹。".to_string());
  }

  let mut saved_names = Vec::with_capacity(input_paths.len());
  let mut failures = Vec::new();

  let total_count = input_paths.len();

  for (index, input_path) in input_paths.into_iter().enumerate() {
    let input = PathBuf::from(&input_path);
    let _ = app.emit(
      "heic-batch-progress",
      HeicBatchProgressPayload {
        current_index: index + 1,
        total_count,
        current_name: file_name_string(&input),
      },
    );
    if !input.exists() {
      failures.push(format!("{input_path}（源文件不存在）"));
      continue;
    }

    let file_name = ensure_jpg_name(&file_name_string(&input));
    let output_path = unique_path_in_directory(&directory, &file_name);
    match convert_heic_with_sips(&input, &output_path) {
      Ok(_) => saved_names.push(file_name_string(&output_path)),
      Err(error) => failures.push(format!("{}（{}）", file_name_string(&input), error)),
    }
  }

  Ok(SavedBatchResult {
    directory_path: directory.to_string_lossy().into_owned(),
    saved_count: saved_names.len(),
    file_names: saved_names,
    failures,
  })
}

#[tauri::command]
async fn convert_heic_file(input_path: String, output_path: String) -> Result<SavedFileResult, String> {
  tauri::async_runtime::spawn_blocking(move || convert_heic_file_blocking(input_path, output_path))
    .await
    .map_err(|err| format!("图片导出任务中断: {err}"))?
}

#[tauri::command]
async fn convert_heic_batch(
  app: tauri::AppHandle,
  input_paths: Vec<String>,
  directory_path: String,
) -> Result<SavedBatchResult, String> {
  tauri::async_runtime::spawn_blocking(move || convert_heic_batch_blocking(app, input_paths, directory_path))
    .await
    .map_err(|err| format!("批量图片导出任务中断: {err}"))?
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
  #[cfg(target_os = "macos")]
  let mut command = {
    let mut cmd = Command::new("open");
    cmd.arg(&path);
    cmd
  };

  #[cfg(target_os = "windows")]
  let mut command = {
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "start", "", &path]);
    cmd
  };

  #[cfg(all(unix, not(target_os = "macos")))]
  let mut command = {
    let mut cmd = Command::new("xdg-open");
    cmd.arg(&path);
    cmd
  };

  let status = command
    .status()
    .map_err(|err| format!("无法打开文件: {err}"))?;

  if status.success() {
    Ok(())
  } else {
    Err("系统未能打开该文件。".to_string())
  }
}

#[tauri::command]
fn reveal_path(path: String) -> Result<(), String> {
  let target = PathBuf::from(&path);
  let target_string = target.to_string_lossy().into_owned();

  #[cfg(target_os = "macos")]
  let mut command = {
    let mut cmd = Command::new("open");
    cmd.args(["-R", &target_string]);
    cmd
  };

  #[cfg(target_os = "windows")]
  let mut command = {
    let mut cmd = Command::new("explorer");
    cmd.arg(format!("/select,{target_string}"));
    cmd
  };

  #[cfg(all(unix, not(target_os = "macos")))]
  let mut command = {
    let mut cmd = Command::new("xdg-open");
    let open_target = target
      .parent()
      .map(Path::to_path_buf)
      .unwrap_or_else(|| PathBuf::from("."));
    cmd.arg(open_target);
    cmd
  };

  let status = command
    .status()
    .map_err(|err| format!("无法打开所在位置: {err}"))?;

  if status.success() {
    Ok(())
  } else {
    Err("系统未能打开所在位置。".to_string())
  }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
  tauri::Builder::default()
    .invoke_handler(tauri::generate_handler![
      pick_heic_files,
      pick_video_files,
      pick_video_file,
      pick_video_output_path,
      check_video_engine_available,
      check_image_engine_available,
      compress_video,
      compress_video_batch,
      pick_image_save_path,
      pick_export_directory,
      convert_heic_file,
      convert_heic_batch,
      open_path,
      reveal_path
    ])
    .setup(|app| {
      if cfg!(debug_assertions) {
        app.handle().plugin(
          tauri_plugin_log::Builder::default()
            .level(log::LevelFilter::Info)
            .build(),
        )?;
      }
      Ok(())
    })
    .run(tauri::generate_context!())
    .expect("error while running tauri application");
}

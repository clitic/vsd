use gpui_kit::App;
use serde::{Deserialize, Serialize};
use vsd::playlist::MediaType;

use crate::{downloads::DownloadStatus, settings::SettingsGlobal};

/// Supported UI languages.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-CN")]
    ZhCn,
}

impl Language {
    pub const ALL: [Language; 2] = [Self::En, Self::ZhCn];

    pub fn display_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::ZhCn => "简体中文",
        }
    }
}

/// Read the active UI language from `SettingsGlobal`.
pub fn lang(cx: &App) -> Language {
    cx.global::<SettingsGlobal>().0.language
}

#[inline]
pub fn pick(language: Language, en: &'static str, zh: &'static str) -> &'static str {
    match language {
        Language::En => en,
        Language::ZhCn => zh,
    }
}

// Common
pub fn app_title(l: Language) -> &'static str {
    pick(l, "Video Stream Downloader", "Video Stream Downloader")
}
pub fn nav_save(l: Language) -> &'static str {
    pick(l, "Save", "保存")
}
pub fn nav_capture(l: Language) -> &'static str {
    pick(l, "Capture", "捕获")
}
pub fn nav_license(l: Language) -> &'static str {
    pick(l, "License", "许可证")
}
pub fn nav_downloads(l: Language) -> &'static str {
    pick(l, "Downloads", "下载")
}
pub fn nav_settings(l: Language) -> &'static str {
    pick(l, "Settings", "设置")
}
pub fn nav_about(l: Language) -> &'static str {
    pick(l, "About", "关于")
}
pub fn github_repo_a11y(l: Language) -> &'static str {
    pick(
        l,
        "Open vsd repository on GitHub",
        "在 GitHub 上打开 vsd 仓库",
    )
}
pub fn browse(l: Language) -> &'static str {
    pick(l, "Browse", "浏览")
}
pub fn show(l: Language) -> &'static str {
    pick(l, "Show", "展开")
}
pub fn hide(l: Language) -> &'static str {
    pick(l, "Hide", "收起")
}
pub fn cancel(l: Language) -> &'static str {
    pick(l, "Cancel", "取消")
}
pub fn copy_all(l: Language) -> &'static str {
    pick(l, "Copy All", "复制全部")
}
pub fn clear_all(l: Language) -> &'static str {
    pick(l, "Clear All", "清空全部")
}
pub fn extra_options(l: Language) -> &'static str {
    pick(l, "Extra Options", "高级选项")
}
pub fn http_headers(l: Language) -> &'static str {
    pick(l, "HTTP Headers", "HTTP 请求头")
}
pub fn cookies_file(l: Language) -> &'static str {
    pick(l, "Cookies File", "Cookies 文件")
}
pub fn headers_placeholder(l: Language) -> &'static str {
    pick(l, "Key: Value (one per line)", "Key: Value（每行一条）")
}
pub fn cookies_path_placeholder(l: Language) -> &'static str {
    pick(
        l,
        "Path to Netscape cookies.txt",
        "Netscape cookies.txt 文件路径",
    )
}
pub fn paste_a11y(l: Language) -> &'static str {
    pick(l, "Paste from clipboard", "从剪贴板粘贴")
}
pub fn clipboard_empty(l: Language) -> &'static str {
    pick(
        l,
        "Clipboard has no text to paste.",
        "剪贴板中没有可粘贴的文本。",
    )
}
pub fn pick_cookies_prompt(l: Language) -> &'static str {
    pick(
        l,
        "Select Netscape cookies.txt",
        "选择 Netscape cookies.txt",
    )
}
pub fn drm_other(l: Language) -> &'static str {
    pick(l, "Other", "其他")
}
pub fn unmuxed(l: Language) -> &'static str {
    pick(l, "Unmuxed", "未封装")
}
pub fn download_finished(l: Language, target: &str) -> String {
    match l {
        Language::En => format!("{target} download finished."),
        Language::ZhCn => format!("{target} 下载完成。"),
    }
}
pub fn download_started(l: Language, target: &str) -> String {
    match l {
        Language::En => format!("{target} download started."),
        Language::ZhCn => format!("{target} 已开始下载。"),
    }
}
pub fn dir_not_found(l: Language, path: &str) -> String {
    match l {
        Language::En => format!("Directory '{path}' does not exist yet."),
        Language::ZhCn => format!("目录“{path}”尚不存在。"),
    }
}

// Settings
pub fn settings_page_title(l: Language) -> &'static str {
    pick(l, "Settings", "设置")
}
pub fn settings_page_subtitle(l: Language) -> &'static str {
    pick(
        l,
        "Download paths, concurrency limits, network defaults, and DRM devices.",
        "配置下载路径、并发限制、网络默认项与 DRM 设备。",
    )
}
pub fn settings_reset_defaults(l: Language) -> &'static str {
    pick(l, "Reset Defaults", "恢复默认")
}
pub fn settings_reset_done(l: Language) -> &'static str {
    pick(l, "Restored default settings.", "已恢复默认设置。")
}
pub fn settings_group_general(l: Language) -> &'static str {
    pick(l, "General", "常规")
}
pub fn settings_language_title(l: Language) -> &'static str {
    pick(l, "Language", "界面语言")
}
pub fn settings_language_desc(l: Language) -> &'static str {
    pick(
        l,
        "Choose the display language used across the application.",
        "选择应用界面显示的语言。",
    )
}
pub fn settings_group_storage(l: Language) -> &'static str {
    pick(l, "Storage & Tools", "存储与工具")
}
pub fn settings_data_dir_title(l: Language) -> &'static str {
    pick(l, "Data Directory", "数据目录")
}
pub fn settings_data_dir_desc(l: Language) -> &'static str {
    pick(
        l,
        "Application settings and download history are stored here.",
        "应用设置和下载历史保存在此目录。",
    )
}
pub fn settings_open_data_dir_a11y(l: Language) -> &'static str {
    pick(l, "Open data directory", "打开数据目录")
}
pub fn settings_download_dir_title(l: Language) -> &'static str {
    pick(l, "Download Directory", "下载目录")
}
pub fn settings_download_dir_desc(l: Language) -> &'static str {
    pick(
        l,
        "Saved videos are placed here. Unmuxed streams and temporary files use a subfolder inside it.",
        "已保存的视频会放在此目录。未封装的流和临时文件存放在其子文件夹中。",
    )
}
pub fn settings_open_download_dir_a11y(l: Language) -> &'static str {
    pick(l, "Open download directory", "打开下载目录")
}
pub fn settings_download_dir_placeholder(l: Language) -> &'static str {
    pick(l, "Select destination folder", "选择保存目录")
}
pub fn settings_pick_download_dir(l: Language) -> &'static str {
    pick(l, "Select Downloads Directory", "选择下载目录")
}
pub fn settings_ffmpeg_title(l: Language) -> &'static str {
    pick(l, "ffmpeg Path", "ffmpeg 路径")
}
pub fn settings_ffmpeg_desc_default(l: Language) -> &'static str {
    pick(
        l,
        "Path to ffmpeg used for muxing streams. Clear to restore system PATH detection.",
        "用于封装音视频流的 ffmpeg 路径。清空后将自动从系统 PATH 检测。",
    )
}
pub fn settings_ffmpeg_desc_fallback(l: Language) -> &'static str {
    pick(
        l,
        "Custom executable not found; falling back to ffmpeg from system PATH.",
        "未找到自定义可执行文件，正在回退使用系统 PATH 中的 ffmpeg。",
    )
}
pub fn settings_ffmpeg_desc_missing(l: Language) -> &'static str {
    pick(
        l,
        "Custom executable not found, and ffmpeg is missing from system PATH.",
        "未找到自定义可执行文件，且系统 PATH 中也未检测到 ffmpeg。",
    )
}
pub fn settings_ffmpeg_placeholder(l: Language) -> &'static str {
    pick(
        l,
        "Auto-detected from PATH, or enter executable path",
        "自动从 PATH 检测，或输入可执行文件路径",
    )
}
pub fn settings_pick_ffmpeg(l: Language) -> &'static str {
    pick(l, "Select ffmpeg Executable", "选择 ffmpeg 可执行文件")
}
pub fn settings_group_engine(l: Language) -> &'static str {
    pick(l, "Download Engine", "下载引擎")
}
pub fn settings_concurrent_title(l: Language) -> &'static str {
    pick(l, "Concurrent Downloads", "同时下载数")
}
pub fn settings_concurrent_desc(l: Language) -> &'static str {
    pick(
        l,
        "Number of queued downloads allowed to run at the same time.",
        "允许同时执行的排队下载任务数量。",
    )
}
pub fn settings_threads_title(l: Language) -> &'static str {
    pick(l, "Download Threads", "下载线程数")
}
pub fn settings_threads_desc(l: Language) -> &'static str {
    pick(
        l,
        "Parallel connections used to fetch segments for each stream.",
        "每个流抓取分片时使用的并发连接数。",
    )
}
pub fn settings_retries_title(l: Language) -> &'static str {
    pick(l, "Segment Retries", "分片重试次数")
}
pub fn settings_retries_desc(l: Language) -> &'static str {
    pick(
        l,
        "Retry attempts for failed or timed-out segment requests.",
        "分片请求失败或超时后的重试次数。",
    )
}
pub fn settings_group_network(l: Language) -> &'static str {
    pick(l, "Network & Request Defaults", "网络与请求默认项")
}
pub fn settings_proxy_title(l: Language) -> &'static str {
    pick(l, "Proxy URL", "代理地址")
}
pub fn settings_proxy_desc(l: Language) -> &'static str {
    pick(
        l,
        "Global proxy applied across playlist fetching, stream capture, and license requests.",
        "应用于播放列表解析、流捕获与许可证请求的全局代理。",
    )
}
pub fn settings_proxy_placeholder(l: Language) -> &'static str {
    pick(
        l,
        "http://127.0.0.1:8080 or socks5://127.0.0.1:1080",
        "http://127.0.0.1:8080 或 socks5://127.0.0.1:1080",
    )
}
pub fn settings_cookies_desc(l: Language) -> &'static str {
    pick(
        l,
        "Netscape cookies file used by default across network requests and browser capture.",
        "默认用于网络请求和浏览器捕获的 Netscape cookies 文件。",
    )
}
pub fn settings_headers_desc(l: Language) -> &'static str {
    pick(
        l,
        "Custom headers sent by default with requests.",
        "默认随请求发送的自定义请求头。",
    )
}
pub fn settings_group_drm(l: Language) -> &'static str {
    pick(l, "DRM Devices", "DRM 设备")
}
pub fn settings_wvd_title(l: Language) -> &'static str {
    pick(l, "Widevine Device (.wvd)", "Widevine 设备 (.wvd)")
}
pub fn settings_wvd_desc(l: Language) -> &'static str {
    pick(
        l,
        "Local Widevine CDM device file used when requesting license keys.",
        "请求许可证密钥时使用的本地 Widevine CDM 设备文件。",
    )
}
pub fn settings_wvd_placeholder(l: Language) -> &'static str {
    pick(l, "Path to device.wvd", "device.wvd 文件路径")
}
pub fn settings_pick_wvd(l: Language) -> &'static str {
    pick(
        l,
        "Select Widevine .wvd Device File",
        "选择 Widevine .wvd 设备文件",
    )
}
pub fn settings_prd_title(l: Language) -> &'static str {
    pick(l, "PlayReady Device (.prd)", "PlayReady 设备 (.prd)")
}
pub fn settings_prd_desc(l: Language) -> &'static str {
    pick(
        l,
        "Local PlayReady CDM device file used when requesting license keys.",
        "请求许可证密钥时使用的本地 PlayReady CDM 设备文件。",
    )
}
pub fn settings_prd_placeholder(l: Language) -> &'static str {
    pick(l, "Path to device.prd", "device.prd 文件路径")
}
pub fn settings_pick_prd(l: Language) -> &'static str {
    pick(
        l,
        "Select PlayReady .prd Device File",
        "选择 PlayReady .prd 设备文件",
    )
}

// Save
pub fn save_page_title(l: Language) -> &'static str {
    pick(l, "Save Streams", "保存流")
}
pub fn save_page_subtitle(l: Language) -> &'static str {
    pick(
        l,
        "Load .m3u, .m3u8, or .mpd playlists, pick streams to download, and supply decryption keys when needed.",
        "加载 .m3u、.m3u8 或 .mpd 播放列表，选择要下载的流，并在需要时提供解密密钥。",
    )
}
pub fn save_url_placeholder(l: Language) -> &'static str {
    pick(
        l,
        "https://example.com/playlist.m3u8, .mpd URL, or local playlist file",
        "https://example.com/playlist.m3u8、.mpd 链接或本地播放列表文件",
    )
}
pub fn save_base_url_placeholder(_l: Language) -> &'static str {
    "https://cdn.example.com/streams/"
}
pub fn save_query_placeholder(_l: Language) -> &'static str {
    "key=value&token=abc123"
}
pub fn save_clip_placeholder(l: Language) -> &'static str {
    pick(l, "01:00-05:30 or 30-90", "01:00-05:30 或 30-90")
}
pub fn save_manual_keys_placeholder(l: Language) -> &'static str {
    pick(
        l,
        "KID:KEY in hex (one per line)",
        "十六进制 KID:KEY（每行一条）",
    )
}
pub fn save_output_placeholder_default(_l: Language) -> &'static str {
    "vsd-output.mp4"
}
pub fn save_select_stream_hint(l: Language) -> &'static str {
    pick(
        l,
        "Select at least one stream above to enable download.",
        "请先在上方至少选择一个流以启用下载。",
    )
}
pub fn save_base_url_label(l: Language) -> &'static str {
    pick(l, "Base URL", "基础 URL")
}
pub fn save_clip_range_label(l: Language) -> &'static str {
    pick(l, "Clip Range", "剪辑区间")
}
pub fn save_query_params_label(l: Language) -> &'static str {
    pick(l, "Query Parameters", "查询参数")
}
pub fn save_load_streams(l: Language) -> &'static str {
    pick(l, "Load Streams", "加载流")
}
pub fn save_loading_streams(l: Language) -> &'static str {
    pick(l, "Loading Streams", "正在加载")
}
pub fn save_pick_playlist_prompt(l: Language) -> &'static str {
    pick(
        l,
        "Select Playlist (.m3u8 / .mpd)",
        "选择播放列表 (.m3u8 / .mpd)",
    )
}
pub fn save_clear_attached_a11y(l: Language) -> &'static str {
    pick(
        l,
        "Clear attached capture headers and cookies",
        "清除从捕获附加的请求头和 Cookies",
    )
}
pub fn save_attached_headers(l: Language, count: usize) -> String {
    match l {
        Language::En => format!("{count} header(s) attached from Capture"),
        Language::ZhCn => format!("已从捕获附加 {count} 个请求头"),
    }
}
pub fn save_attached_browser_cookies(l: Language, count: usize) -> String {
    match l {
        Language::En => format!("{count} browser cookie(s) attached from Capture"),
        Language::ZhCn => format!("已从捕获附加 {count} 条浏览器 Cookies"),
    }
}
pub fn save_available_streams(l: Language) -> &'static str {
    pick(l, "Available Streams", "可用流")
}
pub fn save_selected_count(l: Language, selected: usize, total: usize) -> String {
    match l {
        Language::En => format!("{selected} of {total} selected"),
        Language::ZhCn => format!("已选 {selected} / {total}"),
    }
}
pub fn save_select_all(l: Language) -> &'static str {
    pick(l, "All", "全选")
}
pub fn save_select_none(l: Language) -> &'static str {
    pick(l, "None", "清空")
}
pub fn save_select_reset(l: Language) -> &'static str {
    pick(l, "Reset", "重置")
}
pub fn save_no_streams_found(l: Language) -> &'static str {
    pick(
        l,
        "No streams found in playlist.",
        "播放列表中未找到可用流。",
    )
}
pub fn save_media_group(l: Language, media_type: &MediaType, count: usize) -> String {
    let label = match media_type {
        MediaType::Video => pick(l, "Video", "视频"),
        MediaType::Audio => pick(l, "Audio", "音频"),
        MediaType::Subtitles => pick(l, "Subtitles", "字幕"),
        MediaType::Undefined => pick(l, "Other", "其他"),
    };
    format!("{label} ({count})")
}
pub fn save_col_resolution(l: Language) -> &'static str {
    pick(l, "Resolution", "分辨率")
}
pub fn save_col_language(l: Language) -> &'static str {
    pick(l, "Language", "语言")
}
pub fn save_col_bandwidth(l: Language) -> &'static str {
    pick(l, "Bandwidth", "码率")
}
pub fn save_col_codec(l: Language) -> &'static str {
    pick(l, "Codec", "编码")
}
pub fn save_col_fps(l: Language) -> &'static str {
    pick(l, "FPS", "帧率")
}
pub fn save_col_channels(l: Language) -> &'static str {
    pick(l, "Channels", "声道")
}
pub fn save_col_default_kid(l: Language) -> &'static str {
    pick(l, "Default KID", "默认 KID")
}
pub fn save_col_stream(l: Language) -> &'static str {
    pick(l, "Stream", "流")
}
pub fn save_col_duration(l: Language) -> &'static str {
    pick(l, "Duration", "时长")
}
pub fn save_tag_encrypted(l: Language) -> &'static str {
    pick(l, "Encrypted", "已加密")
}
pub fn save_tag_live(l: Language) -> &'static str {
    pick(l, "LIVE", "直播")
}
pub fn save_decryption_title(l: Language) -> &'static str {
    pick(l, "Decryption", "解密")
}
pub fn save_hls_auto_decrypt(l: Language) -> &'static str {
    pick(
        l,
        "HLS encryption will be decrypted automatically during download.",
        "HLS 加密会在下载过程中自动解密。",
    )
}
pub fn save_required_kids(l: Language, count: usize) -> String {
    match l {
        Language::En => format!("Required Key IDs ({count})"),
        Language::ZhCn => format!("所需 Key ID ({count})"),
    }
}
pub fn save_decryption_keys(l: Language, count: usize) -> String {
    match l {
        Language::En => format!("Decryption Keys ({count})"),
        Language::ZhCn => format!("解密密钥 ({count})"),
    }
}
pub fn save_unsupported_encryption_alert(l: Language, name: &str) -> String {
    match l {
        Language::En => format!(
            "Unsupported encryption ({name}). Use 'Download Encrypted' to save raw segments."
        ),
        Language::ZhCn => format!("不支持的加密方式（{name}）。请使用“下载加密流”保存原始分片。"),
    }
}
pub fn save_unsupported_encryption_toast(l: Language, name: &str) -> String {
    match l {
        Language::En => format!(
            "Unsupported encryption ({name}) detected on selected streams. Use 'Download Encrypted' to save raw segments."
        ),
        Language::ZhCn => {
            format!("所选流包含不支持的加密方式（{name}）。请使用“下载加密流”保存原始分片。")
        }
    }
}
pub fn save_probe_note(l: Language, errors: &str) -> String {
    match l {
        Language::En => format!("Note: {errors}"),
        Language::ZhCn => format!("提示：{errors}"),
    }
}
pub fn save_request_keys_in_license_a11y(l: Language, system: &str) -> String {
    match l {
        Language::En => format!("Request {system} keys in License page"),
        Language::ZhCn => format!("在许可证页面获取 {system} 密钥"),
    }
}
pub fn save_copy_kid_a11y(l: Language) -> &'static str {
    pick(l, "Copy KID", "复制 KID")
}
pub fn save_copied_kid(l: Language) -> &'static str {
    pick(l, "Copied KID to clipboard.", "已将 KID 复制到剪贴板。")
}
pub fn save_output_title(l: Language) -> &'static str {
    pick(l, "Output", "输出")
}
pub fn save_mux_streams_a11y(l: Language) -> &'static str {
    pick(l, "Mux streams", "封装音视频流")
}
pub fn save_reset_filename_a11y(l: Language) -> &'static str {
    pick(l, "Reset output filename", "重置输出文件名")
}
pub fn save_ffmpeg_unavailable(l: Language) -> &'static str {
    pick(
        l,
        "ffmpeg is unavailable. Install ffmpeg or set its path in Settings to enable muxing.",
        "未检测到 ffmpeg。请安装 ffmpeg 或在设置中指定其路径以启用封装。",
    )
}
pub fn save_download_encrypted(l: Language) -> &'static str {
    pick(l, "Download Encrypted", "下载加密流")
}
pub fn save_start_download(l: Language) -> &'static str {
    pick(l, "Start Download", "开始下载")
}
pub fn save_err_empty_playlist_input(l: Language) -> &'static str {
    pick(
        l,
        "Enter a playlist URL or select a local file.",
        "请输入播放列表 URL 或选择本地文件。",
    )
}
pub fn save_warn_select_stream_first(l: Language) -> &'static str {
    pick(
        l,
        "Load a playlist and select at least one stream first.",
        "请先加载播放列表并至少选择一个流。",
    )
}
pub fn save_warn_enter_required_keys(l: Language) -> &'static str {
    pick(
        l,
        "Enter all required decryption keys (KID:KEY) first, or use 'Download Encrypted'.",
        "请先输入所有必需的解密密钥（KID:KEY），或使用“下载加密流”。",
    )
}

// Capture
pub fn capture_title(l: Language) -> &'static str {
    pick(l, "Capture Streams", "捕获流")
}
pub fn capture_subtitle(l: Language) -> &'static str {
    pick(
        l,
        "Launch a Chrome/Chromium window and sniff live playlist requests (.m3u, .m3u8, .mpd).",
        "启动 Chrome/Chromium 窗口并嗅探实时播放列表请求（.m3u、.m3u8、.mpd）。",
    )
}
pub fn capture_url_placeholder(_l: Language) -> &'static str {
    "https://example.com/watch"
}
pub fn capture_start(l: Language) -> &'static str {
    pick(l, "Start Capture", "开始捕获")
}
pub fn capture_stop(l: Language) -> &'static str {
    pick(l, "Stop Capture", "停止捕获")
}
pub fn capture_load_cookies(l: Language) -> &'static str {
    pick(l, "Load Cookies", "加载 Cookies")
}
pub fn capture_load_cookies_a11y(l: Language) -> &'static str {
    pick(
        l,
        "Attach Netscape cookies file",
        "附加 Netscape cookies 文件",
    )
}
pub fn capture_remove_cookies_a11y(l: Language) -> &'static str {
    pick(l, "Remove attached cookies", "移除已附加的 Cookies")
}
pub fn capture_attached_cookies_count(l: Language, count: usize, file_name: &str) -> String {
    match l {
        Language::En => {
            let noun = if count == 1 { "cookie" } else { "cookies" };
            format!("Attached {count} {noun} from {file_name}")
        }
        Language::ZhCn => format!("已从 {file_name} 附加 {count} 条 Cookies"),
    }
}
pub fn capture_attached_cookies(l: Language, file_name: &str) -> String {
    match l {
        Language::En => format!("Attached cookies from {file_name}"),
        Language::ZhCn => format!("已从 {file_name} 附加 Cookies"),
    }
}
pub fn capture_results_title(l: Language) -> &'static str {
    pick(l, "Captured Playlist Links", "已捕获的播放列表链接")
}
pub fn capture_count(l: Language, count: usize) -> String {
    match l {
        Language::En => format!("{count} captured"),
        Language::ZhCn => format!("已捕获 {count} 条"),
    }
}
pub fn capture_empty(l: Language) -> &'static str {
    pick(
        l,
        "No playlist requests captured yet. Start Capture and play the video in Chromium.",
        "尚未捕获到播放列表请求。请点击“开始捕获”并在 Chromium 中播放视频。",
    )
}
pub fn capture_headers_tag(l: Language, count: usize) -> String {
    match l {
        Language::En => format!("{count} header(s)"),
        Language::ZhCn => format!("{count} 个请求头"),
    }
}
pub fn capture_cookies_tag(l: Language, count: usize) -> String {
    match l {
        Language::En => format!("{count} cookie(s)"),
        Language::ZhCn => format!("{count} 条 Cookies"),
    }
}
pub fn capture_post_body(l: Language) -> &'static str {
    pick(l, "POST Body", "POST 请求体")
}
pub fn capture_send_to_save_a11y(l: Language) -> &'static str {
    pick(
        l,
        "Send playlist to Save Stream",
        "将播放列表发送到保存页面",
    )
}
pub fn capture_copy_curl_a11y(l: Language) -> &'static str {
    pick(l, "Copy request as cURL command", "复制请求为 cURL 命令")
}
pub fn capture_copied_curl(l: Language) -> &'static str {
    pick(
        l,
        "Copied request as cURL command.",
        "已将请求复制为 cURL 命令。",
    )
}
pub fn capture_err_empty_url(l: Language) -> &'static str {
    pick(
        l,
        "Enter a webpage URL before starting capture.",
        "开始捕获前请输入网页 URL。",
    )
}

// License
pub fn license_title(l: Language) -> &'static str {
    pick(l, "License & Keys", "许可证与密钥")
}
pub fn license_subtitle(l: Language) -> &'static str {
    pick(
        l,
        "Request Widevine and PlayReady decryption keys from playlists, init segments, or Base64 PSSH.",
        "从播放列表、初始化分片或 Base64 PSSH 获取 Widevine 和 PlayReady 解密密钥。",
    )
}
pub fn license_source_placeholder(l: Language) -> &'static str {
    pick(
        l,
        "https://example.com/manifest.mpd, ./init.mp4, or Base64 PSSH",
        "https://example.com/manifest.mpd、./init.mp4 或 Base64 PSSH",
    )
}
pub fn license_wv_url_label(l: Language) -> &'static str {
    pick(l, "Widevine License URL", "Widevine 许可证 URL")
}
pub fn license_wv_device_label(l: Language) -> &'static str {
    pick(l, "Widevine Device (.wvd)", "Widevine 设备 (.wvd)")
}
pub fn license_wv_device_placeholder(l: Language) -> &'static str {
    pick(l, "Path to .wvd file", ".wvd 文件路径")
}
pub fn license_pick_wvd(l: Language) -> &'static str {
    pick(l, "Select Widevine .wvd device", "选择 Widevine .wvd 设备")
}
pub fn license_pr_url_label(l: Language) -> &'static str {
    pick(l, "PlayReady License URL", "PlayReady 许可证 URL")
}
pub fn license_pr_device_label(l: Language) -> &'static str {
    pick(l, "PlayReady Device (.prd)", "PlayReady 设备 (.prd)")
}
pub fn license_pr_device_placeholder(l: Language) -> &'static str {
    pick(l, "Path to .prd file", ".prd 文件路径")
}
pub fn license_pick_prd(l: Language) -> &'static str {
    pick(
        l,
        "Select PlayReady .prd device",
        "选择 PlayReady .prd 设备",
    )
}
pub fn license_enable_a11y(l: Language, name: &str) -> String {
    match l {
        Language::En => format!("Enable {name}"),
        Language::ZhCn => format!("启用 {name}"),
    }
}
pub fn license_pick_input(l: Language) -> &'static str {
    pick(
        l,
        "Select init.mp4 or playlist file",
        "选择 init.mp4 或播放列表文件",
    )
}
pub fn license_request_keys(l: Language) -> &'static str {
    pick(l, "Request Keys", "获取密钥")
}
pub fn license_requesting_keys(l: Language) -> &'static str {
    pick(l, "Requesting Keys", "正在获取")
}
pub fn license_err_empty_input(l: Language) -> &'static str {
    pick(
        l,
        "Provide a playlist URL, local init.mp4 path, or Base64 PSSH.",
        "请提供播放列表 URL、本地 init.mp4 路径或 Base64 PSSH。",
    )
}
pub fn license_response_title(l: Language) -> &'static str {
    pick(l, "License Response", "许可证响应")
}
pub fn license_no_keys(l: Language) -> &'static str {
    pick(
        l,
        "No content decryption keys were returned.",
        "未返回内容解密密钥。",
    )
}
pub fn license_keys_count(l: Language, count: usize) -> String {
    match l {
        Language::En => format!("Decryption Keys ({count})"),
        Language::ZhCn => format!("解密密钥 ({count})"),
    }
}
pub fn license_pssh_count(l: Language, count: usize) -> String {
    match l {
        Language::En => format!("Raw PSSH Boxes ({count})"),
        Language::ZhCn => format!("原始 PSSH ({count})"),
    }
}
pub fn license_copied_all(l: Language) -> &'static str {
    pick(
        l,
        "Copied all KID:KEY pairs to clipboard.",
        "已将所有 KID:KEY 复制到剪贴板。",
    )
}
pub fn license_copy_key_a11y(l: Language) -> &'static str {
    pick(l, "Copy KID:KEY", "复制 KID:KEY")
}
pub fn license_copied_key(l: Language) -> &'static str {
    pick(
        l,
        "Copied KID:KEY pair to clipboard.",
        "已将 KID:KEY 复制到剪贴板。",
    )
}
pub fn license_copy_pssh_a11y(l: Language) -> &'static str {
    pick(l, "Copy PSSH", "复制 PSSH")
}
pub fn license_copied_pssh(l: Language) -> &'static str {
    pick(l, "Copied PSSH to clipboard.", "已将 PSSH 复制到剪贴板。")
}

// About
pub fn about_title(l: Language) -> &'static str {
    pick(l, "About", "关于")
}
pub fn about_subtitle(l: Language) -> &'static str {
    pick(
        l,
        "Application details and project resources.",
        "应用详情与项目资源。",
    )
}
pub fn about_description(l: Language) -> &'static str {
    pick(
        l,
        env!("CARGO_PKG_DESCRIPTION"),
        "用于从 DASH 清单和 HLS 播放列表下载音视频流的桌面应用。",
    )
}
pub fn about_author(l: Language) -> &'static str {
    pick(l, "Author", "作者")
}
pub fn about_license(l: Language) -> &'static str {
    pick(l, "License", "许可证")
}
pub fn about_docs(l: Language) -> &'static str {
    pick(l, "Documentation", "文档")
}
pub fn about_releases(l: Language) -> &'static str {
    pick(l, "Releases", "版本发布")
}
pub fn about_repo(l: Language) -> &'static str {
    pick(l, "Source Repository", "源码仓库")
}
pub fn about_issues(l: Language) -> &'static str {
    pick(l, "Issue Tracker", "问题反馈")
}

// Downloads
pub fn downloads_page_title(l: Language) -> &'static str {
    pick(l, "Downloads", "下载")
}
pub fn downloads_page_subtitle(l: Language) -> &'static str {
    pick(
        l,
        "Track active transfers, pause or resume jobs, and inspect per-stream progress.",
        "跟踪当前传输任务、暂停或继续下载，并查看各流进度。",
    )
}
pub fn downloads_tab_all(l: Language) -> &'static str {
    pick(l, "All", "全部")
}
pub fn downloads_tab_active(l: Language) -> &'static str {
    pick(l, "Active", "进行中")
}
pub fn downloads_tab_finished(l: Language) -> &'static str {
    pick(l, "Finished", "已结束")
}
pub fn downloads_pause_all(l: Language) -> &'static str {
    pick(l, "Pause All", "全部暂停")
}
pub fn downloads_resume_all(l: Language) -> &'static str {
    pick(l, "Resume All", "全部继续")
}
pub fn downloads_clear_finished(l: Language) -> &'static str {
    pick(l, "Clear Finished", "清除已完成")
}
pub fn downloads_empty_all(l: Language) -> &'static str {
    pick(l, "No downloads yet", "暂无下载任务")
}
pub fn downloads_empty_active(l: Language) -> &'static str {
    pick(l, "No active downloads", "暂无进行中的下载")
}
pub fn downloads_empty_finished(l: Language) -> &'static str {
    pick(l, "No finished downloads", "暂无已结束的下载")
}
pub fn downloads_empty_desc_all(l: Language) -> &'static str {
    pick(
        l,
        "Load a playlist in Save Streams or capture a link in Capture to start downloading.",
        "请在“保存流”页面加载播放列表，或在“捕获”页面嗅探链接以开始下载。",
    )
}
pub fn downloads_empty_desc_filtered(l: Language) -> &'static str {
    pick(
        l,
        "Switch filters above to view downloads in other states.",
        "可切换上方筛选标签查看其他状态的下载任务。",
    )
}
pub fn downloads_status_label(l: Language, status: DownloadStatus) -> &'static str {
    match status {
        DownloadStatus::Queued => pick(l, "Queued", "排队中"),
        DownloadStatus::Downloading => pick(l, "Downloading", "下载中"),
        DownloadStatus::Pausing => pick(l, "Pausing...", "正在暂停..."),
        DownloadStatus::Paused => pick(l, "Paused", "已暂停"),
        DownloadStatus::Muxing => pick(l, "Muxing", "封装中"),
        DownloadStatus::Completed => pick(l, "Completed", "已完成"),
        DownloadStatus::Failed => pick(l, "Failed", "失败"),
    }
}
pub fn downloads_overall(l: Language) -> &'static str {
    pick(l, "Overall", "总进度")
}
pub fn downloads_overall_prog_a11y(l: Language) -> &'static str {
    pick(l, "Overall download progress", "总体下载进度")
}
pub fn downloads_stream_prog_a11y(l: Language) -> &'static str {
    pick(l, "Per-stream download progress", "单个流下载进度")
}
pub fn downloads_all_streams_done(l: Language, total: usize) -> String {
    match l {
        Language::En => format!("{total} / {total} streams downloaded"),
        Language::ZhCn => format!("已下载 {total} / {total} 个流"),
    }
}
pub fn downloads_stream_item_label(l: Language, ix: usize, total: usize, label: &str) -> String {
    match l {
        Language::En => format!("Stream {ix}/{total} \u{00b7} {label}"),
        Language::ZhCn => format!("流 {ix}/{total} \u{00b7} {label}"),
    }
}
pub fn downloads_streams_count(l: Language, count: usize) -> String {
    match l {
        Language::En => format!("Streams ({count})"),
        Language::ZhCn => format!("流明细 ({count})"),
    }
}
pub fn downloads_stream_failed(l: Language) -> &'static str {
    pick(l, "Failed", "失败")
}
pub fn downloads_open_file_a11y(l: Language) -> &'static str {
    pick(l, "Open downloaded file", "打开已下载文件")
}
pub fn downloads_open_folder_a11y(l: Language) -> &'static str {
    pick(l, "Open download folder", "打开下载目录")
}
pub fn downloads_pause_a11y(l: Language) -> &'static str {
    pick(l, "Pause download", "暂停下载")
}
pub fn downloads_resume_a11y(l: Language) -> &'static str {
    pick(l, "Resume download", "继续下载")
}
pub fn downloads_remove_a11y(l: Language) -> &'static str {
    pick(l, "Delete or remove download", "删除或移除下载")
}
pub fn downloads_target_missing_warning(l: Language) -> &'static str {
    pick(
        l,
        "Downloaded file or directory was not found on disk.",
        "磁盘上未找到已下载的文件或目录。",
    )
}
pub fn downloads_remove_dialog_title(l: Language, title: &str) -> String {
    match l {
        Language::En => format!("Remove \"{title}\"?"),
        Language::ZhCn => format!("移除“{title}”？"),
    }
}
pub fn downloads_remove_dialog_desc(
    l: Language,
    title: &str,
    can_delete_disk: bool,
    is_muxed: bool,
) -> String {
    match (l, can_delete_disk, is_muxed) {
        (Language::En, false, _) => format!(
            "Remove '{title}' from the Downloads list? No downloaded files or directory remain on disk."
        ),
        (Language::En, true, true) => format!(
            "Remove '{title}' from the Downloads list only, or also permanently delete the downloaded file and any temporary directory?"
        ),
        (Language::En, true, false) => format!(
            "Remove '{title}' from the Downloads list only, or also permanently delete the download directory and all related files?"
        ),
        (Language::ZhCn, false, _) => {
            format!("仅从下载列表中移除“{title}”？磁盘上已无残留文件或目录。")
        }
        (Language::ZhCn, true, true) => {
            format!("仅从下载列表中移除“{title}”，还是同时永久删除已下载文件及临时目录？")
        }
        (Language::ZhCn, true, false) => {
            format!("仅从下载列表中移除“{title}”，还是同时永久删除下载目录及相关文件？")
        }
    }
}
pub fn downloads_remove_from_list(l: Language) -> &'static str {
    pick(l, "Remove from List", "仅从列表移除")
}
pub fn downloads_delete_files(l: Language) -> &'static str {
    pick(l, "Delete Directory & Files", "删除目录与文件")
}
pub fn downloads_removed_from_list(l: Language, title: &str) -> String {
    match l {
        Language::En => format!("Removed '{title}' from list."),
        Language::ZhCn => format!("已从列表移除“{title}”。"),
    }
}
pub fn downloads_deleted_files(l: Language, title: &str) -> String {
    match l {
        Language::En => format!("Deleted '{title}' and all related files."),
        Language::ZhCn => format!("已删除“{title}”及相关文件。"),
    }
}

use serde::{Deserialize, Serialize};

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

#[inline]
pub fn pick(language: Language, en: &'static str, zh: &'static str) -> &'static str {
    match language {
        Language::En => en,
        Language::ZhCn => zh,
    }
}

macro_rules! tr {
    ($($name:ident => ($en:expr, $zh:expr)),* $(,)?) => {
        $(
            pub fn $name(l: super::Language) -> &'static str {
                super::pick(l, $en, $zh)
            }
        )*
    };
}

pub mod common {
    tr! {
        app_title => ("Video Stream Downloader", "Video Stream Downloader"),
        nav_save => ("Save", "保存"),
        nav_capture => ("Capture", "捕获"),
        nav_license => ("License", "许可证"),
        nav_downloads => ("Downloads", "下载"),
        nav_settings => ("Settings", "设置"),
        nav_about => ("About", "关于"),
        github_repo_a11y => ("Open vsd repository on GitHub", "在 GitHub 上打开 vsd 仓库"),
        browse => ("Browse", "浏览"),
        show => ("Show", "展开"),
        hide => ("Hide", "收起"),
        cancel => ("Cancel", "取消"),
        copy_all => ("Copy All", "复制全部"),
        clear_all => ("Clear All", "清空全部"),
        extra_options => ("Extra Options", "高级选项"),
        http_headers => ("HTTP Headers", "HTTP 请求头"),
        cookies_file => ("Cookies File", "Cookies 文件"),
        headers_placeholder => ("Key: Value (one per line)", "Key: Value（每行一条）"),
        cookies_path_placeholder => ("Path to Netscape cookies.txt", "Netscape cookies.txt 文件路径"),
        paste_a11y => ("Paste from clipboard", "从剪贴板粘贴"),
        clipboard_empty => ("Clipboard has no text to paste.", "剪贴板中没有可粘贴的文本。"),
        pick_cookies_prompt => ("Select Netscape cookies.txt", "选择 Netscape cookies.txt"),
        drm_other => ("Other", "其他"),
        unmuxed => ("Unmuxed", "未封装"),
    }

    pub fn download_finished(l: super::Language, target: &str) -> String {
        match l {
            super::Language::En => format!("{target} download finished."),
            super::Language::ZhCn => format!("{target} 下载完成。"),
        }
    }
    pub fn download_started(l: super::Language, target: &str) -> String {
        match l {
            super::Language::En => format!("{target} download started."),
            super::Language::ZhCn => format!("{target} 已开始下载。"),
        }
    }
    pub fn dir_not_found(l: super::Language, path: &str) -> String {
        match l {
            super::Language::En => format!("Directory '{path}' does not exist yet."),
            super::Language::ZhCn => format!("目录“{path}”尚不存在。"),
        }
    }
}

pub mod about {
    tr! {
        title => ("About", "关于"),
        subtitle => ("Application details and project resources.", "应用详情与项目资源。"),
        description => (env!("CARGO_PKG_DESCRIPTION"), "用于从 DASH 清单和 HLS 播放列表下载音视频流的桌面应用。"),
        author => ("Author", "作者"),
        license => ("License", "许可证"),
        docs => ("Documentation", "文档"),
        releases => ("Releases", "版本发布"),
        repo => ("Source Repository", "源码仓库"),
        issues => ("Issue Tracker", "问题反馈"),
    }
}

pub mod capture {
    use super::Language;

    tr! {
        title => ("Capture Streams", "捕获流"),
        subtitle => ("Launch a Chrome/Chromium window and sniff live playlist requests (.m3u, .m3u8, .mpd).", "启动 Chrome/Chromium 窗口并嗅探实时播放列表请求（.m3u、.m3u8、.mpd）。"),
        url_placeholder => ("https://example.com/watch", "https://example.com/watch"),
        start => ("Start Capture", "开始捕获"),
        stop => ("Stop Capture", "停止捕获"),
        load_cookies => ("Load Cookies", "加载 Cookies"),
        load_cookies_a11y => ("Attach Netscape cookies file", "附加 Netscape cookies 文件"),
        remove_cookies_a11y => ("Remove attached cookies", "移除已附加的 Cookies"),
        results_title => ("Captured Playlist Links", "已捕获的播放列表链接"),
        empty => ("No playlist requests captured yet. Start Capture and play the video in Chromium.", "尚未捕获到播放列表请求。请点击“开始捕获”并在 Chromium 中播放视频。"),
        post_body => ("POST Body", "POST 请求体"),
        send_to_save_a11y => ("Send playlist to Save Stream", "将播放列表发送到保存页面"),
        copy_curl_a11y => ("Copy request as cURL command", "复制请求为 cURL 命令"),
        copied_curl => ("Copied request as cURL command.", "已将请求复制为 cURL 命令。"),
        err_empty_url => ("Enter a webpage URL before starting capture.", "开始捕获前请输入网页 URL。"),
    }

    pub fn attached_cookies_count(l: Language, count: usize, file_name: &str) -> String {
        match l {
            Language::En => format!(
                "Attached {count} {} from {file_name}",
                if count == 1 { "cookie" } else { "cookies" }
            ),
            Language::ZhCn => format!("已从 {file_name} 附加 {count} 条 Cookies"),
        }
    }
    pub fn attached_cookies(l: Language, file_name: &str) -> String {
        match l {
            Language::En => format!("Attached cookies from {file_name}"),
            Language::ZhCn => format!("已从 {file_name} 附加 Cookies"),
        }
    }
    pub fn count(l: Language, count: usize) -> String {
        match l {
            Language::En => format!("{count} captured"),
            Language::ZhCn => format!("已捕获 {count} 条"),
        }
    }
    pub fn headers_tag(l: Language, count: usize) -> String {
        match l {
            Language::En => format!("{count} header(s)"),
            Language::ZhCn => format!("{count} 个请求头"),
        }
    }
    pub fn cookies_tag(l: Language, count: usize) -> String {
        match l {
            Language::En => format!("{count} cookie(s)"),
            Language::ZhCn => format!("{count} 条 Cookies"),
        }
    }
}

pub mod downloads {
    use super::Language;

    tr! {
        page_title => ("Downloads", "下载"),
        page_subtitle => ("Track active transfers, pause or resume jobs, and inspect per-stream progress.", "跟踪当前传输任务、暂停或继续下载，并查看各流进度。"),
        tab_all => ("All", "全部"),
        tab_active => ("Active", "进行中"),
        tab_finished => ("Finished", "已结束"),
        pause_all => ("Pause All", "全部暂停"),
        resume_all => ("Resume All", "全部继续"),
        clear_finished => ("Clear Finished", "清除已完成"),
        empty_all => ("No downloads yet", "暂无下载任务"),
        empty_active => ("No active downloads", "暂无进行中的下载"),
        empty_finished => ("No finished downloads", "暂无已结束的下载"),
        empty_desc_all => ("Load a playlist in Save Streams or capture a link in Capture to start downloading.", "请在“保存流”页面加载播放列表，或在“捕获”页面嗅探链接以开始下载。"),
        empty_desc_filtered => ("Switch filters above to view downloads in other states.", "可切换上方筛选标签查看其他状态的下载任务。"),
        status_queued => ("Queued", "排队中"),
        status_downloading => ("Downloading", "下载中"),
        status_pausing => ("Pausing...", "正在暂停..."),
        status_paused => ("Paused", "已暂停"),
        status_muxing => ("Muxing", "封装中"),
        status_completed => ("Completed", "已完成"),
        status_failed => ("Failed", "失败"),
        overall => ("Overall", "总进度"),
        overall_prog_a11y => ("Overall download progress", "总体下载进度"),
        stream_prog_a11y => ("Per-stream download progress", "单个流下载进度"),
        stream_failed => ("Failed", "失败"),
        open_file_a11y => ("Open downloaded file", "打开已下载文件"),
        open_folder_a11y => ("Open download folder", "打开下载目录"),
        pause_a11y => ("Pause download", "暂停下载"),
        resume_a11y => ("Resume download", "继续下载"),
        remove_a11y => ("Delete or remove download", "删除或移除下载"),
        target_missing_warning => ("Downloaded file or directory was not found on disk.", "磁盘上未找到已下载的文件或目录。"),
        remove_from_list => ("Remove from List", "仅从列表移除"),
        delete_files => ("Delete Directory & Files", "删除目录与文件"),
    }

    pub fn all_streams_done(l: Language, total: usize) -> String {
        match l {
            Language::En => format!("{total} / {total} streams downloaded"),
            Language::ZhCn => format!("已下载 {total} / {total} 个流"),
        }
    }
    pub fn stream_item_label(l: Language, ix: usize, total: usize, label: &str) -> String {
        match l {
            Language::En => format!("Stream {ix}/{total} \u{00b7} {label}"),
            Language::ZhCn => format!("流 {ix}/{total} \u{00b7} {label}"),
        }
    }
    pub fn streams_count(l: Language, count: usize) -> String {
        match l {
            Language::En => format!("Streams ({count})"),
            Language::ZhCn => format!("流明细 ({count})"),
        }
    }
    pub fn remove_dialog_title(l: Language, title: &str) -> String {
        match l {
            Language::En => format!("Remove \"{title}\"?"),
            Language::ZhCn => format!("移除“{title}”？"),
        }
    }
    pub fn remove_dialog_desc(
        l: Language,
        title: &str,
        can_delete: bool,
        is_muxed: bool,
    ) -> String {
        match (l, can_delete, is_muxed) {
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
    pub fn removed_from_list(l: Language, title: &str) -> String {
        match l {
            Language::En => format!("Removed '{title}' from list."),
            Language::ZhCn => format!("已从列表移除“{title}”。"),
        }
    }
    pub fn deleted_files(l: Language, title: &str) -> String {
        match l {
            Language::En => format!("Deleted '{title}' and all related files."),
            Language::ZhCn => format!("已删除“{title}”及相关文件。"),
        }
    }
}

pub mod license {
    use super::Language;

    tr! {
        title => ("License & Keys", "许可证与密钥"),
        subtitle => ("Request Widevine and PlayReady decryption keys from playlists, init segments, or Base64 PSSH.", "从播放列表、初始化分片或 Base64 PSSH 获取 Widevine 和 PlayReady 解密密钥。"),
        source_placeholder => ("https://example.com/manifest.mpd, ./init.mp4, or Base64 PSSH", "https://example.com/manifest.mpd、./init.mp4 或 Base64 PSSH"),
        wv_url_label => ("Widevine License URL", "Widevine 许可证 URL"),
        wv_device_label => ("Widevine Device (.wvd)", "Widevine 设备 (.wvd)"),
        wv_device_placeholder => ("Path to .wvd file", ".wvd 文件路径"),
        pick_wvd => ("Select Widevine .wvd device", "选择 Widevine .wvd 设备"),
        pr_url_label => ("PlayReady License URL", "PlayReady 许可证 URL"),
        pr_device_label => ("PlayReady Device (.prd)", "PlayReady 设备 (.prd)"),
        pr_device_placeholder => ("Path to .prd file", ".prd 文件路径"),
        pick_prd => ("Select PlayReady .prd device", "选择 PlayReady .prd 设备"),
        pick_input => ("Select init.mp4 or playlist file", "选择 init.mp4 或播放列表文件"),
        request_keys => ("Request Keys", "获取密钥"),
        requesting_keys => ("Requesting Keys", "正在获取"),
        err_empty_input => ("Provide a playlist URL, local init.mp4 path, or Base64 PSSH.", "请提供播放列表 URL、本地 init.mp4 路径或 Base64 PSSH。"),
        response_title => ("License Response", "许可证响应"),
        no_keys => ("No content decryption keys were returned.", "未返回内容解密密钥。"),
        copied_all => ("Copied all KID:KEY pairs to clipboard.", "已将所有 KID:KEY 复制到剪贴板。"),
        copy_key_a11y => ("Copy KID:KEY", "复制 KID:KEY"),
        copied_key => ("Copied KID:KEY pair to clipboard.", "已将 KID:KEY 复制到剪贴板。"),
        copy_pssh_a11y => ("Copy PSSH", "复制 PSSH"),
        copied_pssh => ("Copied PSSH to clipboard.", "已将 PSSH 复制到剪贴板。"),
    }

    pub fn enable_a11y(l: Language, name: &str) -> String {
        match l {
            Language::En => format!("Enable {name}"),
            Language::ZhCn => format!("启用 {name}"),
        }
    }
    pub fn keys_count(l: Language, count: usize) -> String {
        match l {
            Language::En => format!("Decryption Keys ({count})"),
            Language::ZhCn => format!("解密密钥 ({count})"),
        }
    }
    pub fn pssh_count(l: Language, count: usize) -> String {
        match l {
            Language::En => format!("Raw PSSH Boxes ({count})"),
            Language::ZhCn => format!("原始 PSSH ({count})"),
        }
    }
}

pub mod save {
    use super::Language;

    tr! {
        page_title => ("Save Streams", "保存流"),
        page_subtitle => ("Load .m3u, .m3u8, or .mpd playlists, pick streams to download, and supply decryption keys when needed.", "加载 .m3u、.m3u8 或 .mpd 播放列表，选择要下载的流，并在需要时提供解密密钥。"),
        url_placeholder => ("https://example.com/playlist.m3u8, .mpd URL, or local playlist file", "https://example.com/playlist.m3u8、.mpd 链接或本地播放列表文件"),
        base_url_placeholder => ("https://cdn.example.com/streams/", "https://cdn.example.com/streams/"),
        query_placeholder => ("key=value&token=abc123", "key=value&token=abc123"),
        clip_placeholder => ("01:00-05:30 or 30-90", "01:00-05:30 或 30-90"),
        manual_keys_placeholder => ("KID:KEY in hex (one per line)", "十六进制 KID:KEY（每行一条）"),
        output_placeholder_default => ("vsd-output.mp4", "vsd-output.mp4"),
        select_stream_hint => ("Select at least one stream above to enable download.", "请先在上方至少选择一个流以启用下载。"),
        base_url_label => ("Base URL", "基础 URL"),
        clip_range_label => ("Clip Range", "剪辑区间"),
        query_params_label => ("Query Parameters", "查询参数"),
        load_streams => ("Load Streams", "加载流"),
        loading_streams => ("Loading Streams", "正在加载"),
        pick_playlist_prompt => ("Select Playlist (.m3u8 / .mpd)", "选择播放列表 (.m3u8 / .mpd)"),
        clear_attached_a11y => ("Clear attached capture headers and cookies", "清除从捕获附加的请求头和 Cookies"),
        available_streams => ("Available Streams", "可用流"),
        select_all => ("All", "全选"),
        select_none => ("None", "清空"),
        select_reset => ("Reset", "重置"),
        no_streams_found => ("No streams found in playlist.", "播放列表中未找到可用流。"),
        media_video => ("Video", "视频"),
        media_audio => ("Audio", "音频"),
        media_subtitles => ("Subtitles", "字幕"),
        media_other => ("Other", "其他"),
        col_resolution => ("Resolution", "分辨率"),
        col_language => ("Language", "语言"),
        col_bandwidth => ("Bandwidth", "码率"),
        col_codec => ("Codec", "编码"),
        col_fps => ("FPS", "帧率"),
        col_channels => ("Channels", "声道"),
        col_default_kid => ("Default KID", "默认 KID"),
        col_stream => ("Stream", "流"),
        col_duration => ("Duration", "时长"),
        tag_encrypted => ("Encrypted", "已加密"),
        tag_live => ("LIVE", "直播"),
        decryption_title => ("Decryption", "解密"),
        hls_auto_decrypt => ("HLS encryption will be decrypted automatically during download.", "HLS 加密会在下载过程中自动解密。"),
        copy_kid_a11y => ("Copy KID", "复制 KID"),
        copied_kid => ("Copied KID to clipboard.", "已将 KID 复制到剪贴板。"),
        output_title => ("Output", "输出"),
        mux_streams_a11y => ("Mux streams", "封装音视频流"),
        reset_filename_a11y => ("Reset output filename", "重置输出文件名"),
        ffmpeg_unavailable => ("ffmpeg is unavailable. Install ffmpeg or set its path in Settings to enable muxing.", "未检测到 ffmpeg。请安装 ffmpeg 或在设置中指定其路径以启用封装。"),
        download_encrypted => ("Download Encrypted", "下载加密流"),
        start_download => ("Start Download", "开始下载"),
        err_empty_playlist_input => ("Enter a playlist URL or select a local file.", "请输入播放列表 URL 或选择本地文件。"),
        warn_select_stream_first => ("Load a playlist and select at least one stream first.", "请先加载播放列表并至少选择一个流。"),
        warn_enter_required_keys => ("Enter all required decryption keys (KID:KEY) first, or use 'Download Encrypted'.", "请先输入所有必需的解密密钥（KID:KEY），或使用“下载加密流”。"),
    }

    pub fn attached_headers(l: Language, count: usize) -> String {
        match l {
            Language::En => format!("{count} header(s) attached from Capture"),
            Language::ZhCn => format!("已从捕获附加 {count} 个请求头"),
        }
    }
    pub fn attached_browser_cookies(l: Language, count: usize) -> String {
        match l {
            Language::En => format!("{count} browser cookie(s) attached from Capture"),
            Language::ZhCn => format!("已从捕获附加 {count} 条浏览器 Cookies"),
        }
    }
    pub fn selected_count(l: Language, selected: usize, total: usize) -> String {
        match l {
            Language::En => format!("{selected} of {total} selected"),
            Language::ZhCn => format!("已选 {selected} / {total}"),
        }
    }
    pub fn required_kids(l: Language, count: usize) -> String {
        match l {
            Language::En => format!("Required Key IDs ({count})"),
            Language::ZhCn => format!("所需 Key ID ({count})"),
        }
    }
    pub fn decryption_keys(l: Language, count: usize) -> String {
        match l {
            Language::En => format!("Decryption Keys ({count})"),
            Language::ZhCn => format!("解密密钥 ({count})"),
        }
    }
    pub fn unsupported_encryption_alert(l: Language, name: &str) -> String {
        match l {
            Language::En => format!(
                "Unsupported encryption ({name}). Use 'Download Encrypted' to save raw segments."
            ),
            Language::ZhCn => {
                format!("不支持的加密方式（{name}）。请使用“下载加密流”保存原始分片。")
            }
        }
    }
    pub fn unsupported_encryption_toast(l: Language, name: &str) -> String {
        match l {
            Language::En => format!(
                "Unsupported encryption ({name}) detected on selected streams. Use 'Download Encrypted' to save raw segments."
            ),
            Language::ZhCn => {
                format!("所选流包含不支持的加密方式（{name}）。请使用“下载加密流”保存原始分片。")
            }
        }
    }
    pub fn probe_note(l: Language, errors: &str) -> String {
        match l {
            Language::En => format!("Note: {errors}"),
            Language::ZhCn => format!("提示：{errors}"),
        }
    }
    pub fn request_keys_in_license_a11y(l: Language, system: &str) -> String {
        match l {
            Language::En => format!("Request {system} keys in License page"),
            Language::ZhCn => format!("在许可证页面获取 {system} 密钥"),
        }
    }
}

pub mod settings {
    tr! {
        page_title => ("Settings", "设置"),
        page_subtitle => ("Download paths, concurrency limits, network defaults, and DRM devices.", "配置下载路径、并发限制、网络默认项与 DRM 设备。"),
        reset_defaults => ("Reset Defaults", "恢复默认"),
        reset_done => ("Restored default settings.", "已恢复默认设置。"),
        group_general => ("General", "常规"),
        language_title => ("Language", "界面语言"),
        language_desc => ("Choose the display language used across the application.", "选择应用界面显示的语言。"),
        group_storage => ("Storage & Tools", "存储与工具"),
        data_dir_title => ("Data Directory", "数据目录"),
        data_dir_desc => ("Application settings and download history are stored here.", "应用设置和下载历史保存在此目录。"),
        open_data_dir_a11y => ("Open data directory", "打开数据目录"),
        download_dir_title => ("Download Directory", "下载目录"),
        download_dir_desc => ("Saved videos are placed here. Unmuxed streams and temporary files use a subfolder inside it.", "已保存的视频会放在此目录。未封装的流和临时文件存放在其子文件夹中。"),
        open_download_dir_a11y => ("Open download directory", "打开下载目录"),
        download_dir_placeholder => ("Select destination folder", "选择保存目录"),
        pick_download_dir => ("Select Downloads Directory", "选择下载目录"),
        ffmpeg_title => ("ffmpeg Path", "ffmpeg 路径"),
        ffmpeg_desc_default => ("Path to ffmpeg used for muxing streams. Clear to restore system PATH detection.", "用于封装音视频流的 ffmpeg 路径。清空后将自动从系统 PATH 检测。"),
        ffmpeg_desc_fallback => ("Custom executable not found; falling back to ffmpeg from system PATH.", "未找到自定义可执行文件，正在回退使用系统 PATH 中的 ffmpeg。"),
        ffmpeg_desc_missing => ("Custom executable not found, and ffmpeg is missing from system PATH.", "未找到自定义可执行文件，且系统 PATH 中也未检测到 ffmpeg。"),
        ffmpeg_placeholder => ("Auto-detected from PATH, or enter executable path", "自动从 PATH 检测，或输入可执行文件路径"),
        pick_ffmpeg => ("Select ffmpeg Executable", "选择 ffmpeg 可执行文件"),
        group_engine => ("Download Engine", "下载引擎"),
        concurrent_title => ("Concurrent Downloads", "同时下载数"),
        concurrent_desc => ("Number of queued downloads allowed to run at the same time.", "允许同时执行的排队下载任务数量。"),
        threads_title => ("Download Threads", "下载线程数"),
        threads_desc => ("Parallel connections used to fetch segments for each stream.", "每个流抓取分片时使用的并发连接数。"),
        retries_title => ("Segment Retries", "分片重试次数"),
        retries_desc => ("Retry attempts for failed or timed-out segment requests.", "分片请求失败或超时后的重试次数。"),
        group_network => ("Network & Request Defaults", "网络与请求默认项"),
        proxy_title => ("Proxy URL", "代理地址"),
        proxy_desc => ("Global proxy applied across playlist fetching, stream capture, and license requests.", "应用于播放列表解析、流捕获与许可证请求的全局代理。"),
        proxy_placeholder => ("http://127.0.0.1:8080 or socks5://127.0.0.1:1080", "http://127.0.0.1:8080 或 socks5://127.0.0.1:1080"),
        cookies_desc => ("Netscape cookies file used by default across network requests and browser capture.", "默认用于网络请求和浏览器捕获的 Netscape cookies 文件。"),
        headers_desc => ("Custom headers sent by default with requests.", "默认随请求发送的自定义请求头。"),
        group_drm => ("DRM Devices", "DRM 设备"),
        wvd_title => ("Widevine Device (.wvd)", "Widevine 设备 (.wvd)"),
        wvd_desc => ("Local Widevine CDM device file used when requesting license keys.", "请求许可证密钥时使用的本地 Widevine CDM 设备文件。"),
        wvd_placeholder => ("Path to device.wvd", "device.wvd 文件路径"),
        pick_wvd => ("Select Widevine .wvd Device File", "选择 Widevine .wvd 设备文件"),
        prd_title => ("PlayReady Device (.prd)", "PlayReady 设备 (.prd)"),
        prd_desc => ("Local PlayReady CDM device file used when requesting license keys.", "请求许可证密钥时使用的本地 PlayReady CDM 设备文件。"),
        prd_placeholder => ("Path to device.prd", "device.prd 文件路径"),
        pick_prd => ("Select PlayReady .prd Device File", "选择 PlayReady .prd 设备文件"),
    }
}

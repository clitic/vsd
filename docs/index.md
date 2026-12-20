---
icon: lucide/house
---

# VSD

**V**ideo **S**tream **D**ownloader is a command-line utility and Rust library for downloading video streams from [DASH](https://en.wikipedia.org/wiki/Dynamic_Adaptive_Streaming_over_HTTP) `.mpd` manifests and [HLS](https://en.wikipedia.org/wiki/HTTP_Live_Streaming) `.m3u8` playlists. It handles multi-threaded segment fetching, DRM decryption, subtitle extraction, and ffmpeg-based muxing.

<div align="center">
  <img src="https://raw.githubusercontent.com/clitic/vsd/refs/heads/main/docs/assets/vsd-desktop.gif" width="300px">
  <img src="https://raw.githubusercontent.com/clitic/vsd/refs/heads/main/docs/assets/showcase.gif" width="398px">
</div>

## Features

- [x] **Desktop App Support**: `vsd-desktop` companion app for stream selection, browser capture, DRM license requests, and queued downloads.
- [x] **DASH & HLS Support**: Supports both DASH `.mpd` manifests and HLS `.m3u8` playlists.
- [x] **DRM Support**: Decrypt protected content using keys acquired from Widevine and PlayReady license servers.
- [x] **Subtitles Extraction**: Extract subtitle tracks from fragmented mp4 streams.
- [x] **Multi-threaded Downloads**: Fetch media segments concurrently with customizable thread counts to maximize bandwidth.
- [x] **Rust Library Support**: Integrate `vsd` directly into your rust projects as a library.
- [ ] **Live Stream Downloading**: Live stream downloading is not yet supported.

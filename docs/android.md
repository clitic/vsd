---
icon: fontawesome/brands/android
---

# Android Support

1. Install [Termux](https://f-droid.org/en/packages/com.termux) app on your device, then enable storage permissions manually from its settings page. After that, run the following commands in the terminal.

    ```bash
    pkg update
    pkg upgrade
    pkg install ffmpeg
    ln -s /storage/emulated/0/Download download
    ```

2. Install [vsd in Termux](https://clitic.github.io/vsd/build/#termux). Currently, only `arm64-v8a` pre-built binaries are available, which can be installed using this command.

    ```bash
    curl -L https://github.com/clitic/vsd/releases/download/vsd-{{ version }}/vsd-{{ version }}-aarch64-linux-android.tar.xz | tar xJC $PREFIX/bin
    ```

3. Use third-party browsers like [Lemur Browser](https://play.google.com/store/apps/details?id=com.lemurbrowser.exts) (*developer tools*) or [Via Browser](https://play.google.com/store/apps/details?id=mark.via.gp) (*tools > resource sniffer*) to find playlists on websites.

4. Now run the `vsd` command as usual. The streams will be downloaded directly into your Android's Downloads folder.

    ```bash
    cd download
    vsd save -o video.mp4 https://..
    ```

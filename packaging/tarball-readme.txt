boorur for Linux x86_64

Extract the archive and run ./boorur from the extracted directory in a desktop
session. The application uses your regular XDG configuration and data paths.

The executable is built on Ubuntu 24.04 LTS. It needs glibc 2.39 or newer,
GTK 3, WebKitGTK 4.1 and the desktop D-Bus session. On Ubuntu 24.04 and Debian 13
install libgtk-3-0t64 and libwebkit2gtk-4.1-0 using your package manager.

Install libmpv2 for embedded video playback and mpv for the external player.
For Gelbooru credentials, run a desktop Secret Service such as GNOME Keyring
or a KWallet setup that exposes org.freedesktop.secrets.

See LICENSE and licenses/ for distribution terms.

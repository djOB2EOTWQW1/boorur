use booru_storage::PlaybackPreferences;
use std::{
    fs::File,
    io::{self, Seek, Write},
    os::{
        fd::OwnedFd,
        unix::{net::UnixStream, process::CommandExt},
    },
    process::{Child, Command, Stdio},
};
const PLAYER: &str = "/usr/bin/mpv";

pub(super) fn available() -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(PLAYER).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}
pub(super) struct External {
    child: Child,
    channel: UnixStream,
}
impl External {
    pub fn start(mut input: File, private: bool, p: PlaybackPreferences) -> io::Result<Self> {
        if private {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        input.rewind()?;
        let (channel, peer) = UnixStream::pair()?;
        channel.set_nonblocking(true)?;
        let mut cmd = Command::new(PLAYER);
        cmd.env_clear();
        for key in [
            "DISPLAY",
            "WAYLAND_DISPLAY",
            "XDG_RUNTIME_DIR",
            "XAUTHORITY",
            "PULSE_SERVER",
            "LANG",
        ] {
            if let Some(value) = std::env::var_os(key) {
                cmd.env(key, value);
            }
        }
        let parent = std::process::id();
        // Only async-signal-safe syscalls between fork and exec. Cover parent death before prctl.
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0
                    || libc::getppid() as u32 != parent
                {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                Ok(())
            });
        }
        let child = cmd
            .stdin(input)
            .stdout(Stdio::from(OwnedFd::from(peer)))
            .stderr(Stdio::null())
            .args([
                "--no-config",
                "--no-terminal",
                "--no-load-scripts",
                "--no-ytdl",
                "--no-autoload-files",
                "--no-resume-playback",
                "--no-save-position-on-quit",
                "--no-access-references",
                "--no-cache",
                "--no-cache-on-disk",
                "--demuxer-max-back-bytes=0",
                "--demuxer=lavf",
                "--demuxer-lavf-o=protocol_whitelist=fd",
                "--input-ipc-client=fd://1",
                "--drag-and-drop=no",
                "--pause",
            ])
            .arg(format!("--demuxer-max-bytes={}MiB", p.cache))
            .arg(format!("--volume={}", p.volume))
            .arg(if p.mute { "--mute=yes" } else { "--mute=no" })
            .arg(if p.repeat {
                "--loop-file=inf"
            } else {
                "--loop-file=no"
            })
            .arg("fd://0")
            .spawn()?;
        Ok(Self { child, channel })
    }
    pub fn pause(&mut self, paused: bool) -> io::Result<()> {
        writeln!(
            self.channel,
            "{{\"command\":[\"set_property\",\"pause\",{paused}]}}"
        )
    }
    pub fn running(&mut self) -> io::Result<bool> {
        let mut buf = [0; 4096];
        use std::io::Read;
        let _ = self.channel.read(&mut buf);
        match self.child.try_wait()? {
            Some(s) if !s.success() => Err(io::ErrorKind::BrokenPipe.into()),
            Some(_) => Ok(false),
            None => Ok(true),
        }
    }
}
impl Drop for External {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

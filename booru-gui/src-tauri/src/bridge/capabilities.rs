use super::dto::{Command, Error, Result};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Available,
    UnsupportedPlatform,
    MissingLibmpv,
    MissingExternalMpv,
    #[cfg(windows)]
    MemoryMeasurementUnavailable,
}

impl Availability {
    pub fn require(self) -> Result<()> {
        match self {
            Self::Available => Ok(()),
            reason => Err(Error::CommandUnavailable { reason }),
        }
    }
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct Capabilities {
    pub viewer: Availability,
    pub detached_viewer: Availability,
    pub video: Availability,
    pub animation: Availability,
    pub inline_playback: Availability,
    pub external_player: Availability,
    pub open_saved: Availability,
    pub open_folder: Availability,
    pub open_link: Availability,
    pub copy_post: Availability,
    pub memory: Availability,
}

impl Capabilities {
    fn for_platform(linux: bool, windows: bool, libmpv: bool, external_mpv: bool) -> Self {
        use Availability::*;
        let native = if linux {
            Available
        } else {
            UnsupportedPlatform
        };
        let optional = |present: bool, missing| {
            if linux && !present { missing } else { native }
        };
        let shell = if windows { Available } else { native };
        Self {
            viewer: native,
            detached_viewer: native,
            video: optional(libmpv, MissingLibmpv),
            animation: native,
            inline_playback: native,
            external_player: optional(external_mpv, MissingExternalMpv),
            open_saved: shell,
            open_folder: shell,
            open_link: shell,
            copy_post: shell,
            memory: shell,
        }
    }

    pub fn current() -> Self {
        static CAPABILITIES: std::sync::OnceLock<Capabilities> = std::sync::OnceLock::new();
        *CAPABILITIES.get_or_init(|| {
            #[cfg(target_os = "linux")]
            return Self::for_platform(
                true,
                false,
                crate::playback::has_libmpv(),
                crate::playback::has_external_mpv(),
            );
            #[cfg(not(target_os = "linux"))]
            Self::for_platform(false, cfg!(windows), false, false)
        })
    }

    pub fn check_main(
        self,
        command: &Command,
        authorize: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let availability = match command {
            Command::Viewer { detached, .. } if *detached => self.detached_viewer,
            Command::Viewer { .. } | Command::CloseViewer => self.viewer,
            Command::PlaybackOpen { .. }
            | Command::PlaybackBounds { .. }
            | Command::PlaybackClose { .. } => self.inline_playback,
            Command::OpenSaved { .. } | Command::LocalMediaOpen { .. } => self.open_saved,
            Command::OpenPost { .. } => self.open_link,
            Command::CopyPost { .. } => self.copy_post,
            _ => return Ok(()),
        };
        authorize()?;
        match command {
            Command::Viewer { menu, .. } if !menu.valid() => return Err(Error::InvalidArguments),
            Command::PlaybackOpen { bounds, menu, .. } if !bounds.valid() || !menu.valid() => {
                return Err(Error::InvalidArguments);
            }
            Command::PlaybackBounds { bounds, .. } if !bounds.valid() => {
                return Err(Error::InvalidArguments);
            }
            _ => {}
        }
        availability.require()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn supported_and_unsupported_commands_share_the_wire_format() {
        let menu = json!({"revision":1,"items":[], "text":{
            "loading":"","failed":"","retry":"","details":"","original":"","decode":"","limit":"","missing":""
        }});
        let bounds = json!({"feed":false,"x":1,"y":1,"width":200,"height":200,"viewport":800});
        for wire in [
            json!({"op":"viewer","selection":"a","detached":false,"menu":menu}),
            json!({"op":"viewer","selection":"a","detached":true,"menu":menu}),
            json!({"op":"close_viewer"}),
            json!({"op":"playback_open","selection":"a","original":false,"menu":menu,"bounds":bounds}),
            json!({"op":"playback_bounds","selection":"a","revision":1,"bounds":bounds}),
            json!({"op":"playback_close","selection":"a","revision":1}),
            json!({"op":"open_saved","job_id":"1"}),
            json!({"op":"open_post","selection":"a"}),
            json!({"op":"copy_post","selection":"a","field":"id"}),
        ] {
            let cmd = serde_json::from_value(wire).unwrap();
            assert!(
                Capabilities::for_platform(true, false, true, true)
                    .check_main(&cmd, || Ok(()))
                    .is_ok()
            );
            let err = Capabilities::for_platform(false, false, false, false)
                .check_main(&cmd, || Ok(()))
                .unwrap_err();
            assert_eq!(
                serde_json::to_value(err).unwrap(),
                json!({
                    "code": "command_unavailable", "reason": "unsupported_platform"
                })
            );
            assert!(matches!(
                Capabilities::for_platform(false, false, false, false)
                    .check_main(&cmd, || Err(Error::Stale)),
                Err(Error::Stale)
            ));
            let windows = Capabilities::for_platform(false, true, false, false);
            let supported_on_windows = matches!(
                cmd,
                Command::OpenSaved { .. } | Command::OpenPost { .. } | Command::CopyPost { .. }
            );
            assert_eq!(
                windows.check_main(&cmd, || Ok(())).is_ok(),
                supported_on_windows
            );
            #[cfg(windows)]
            assert_eq!(
                Capabilities::current().check_main(&cmd, || Ok(())).is_ok(),
                supported_on_windows
            );
        }

        let malformed =
            serde_json::from_value::<Command>(json!({"op":"playback_close","selection":"a"}));
        assert!(malformed.is_err());
    }

    #[test]
    fn missing_players_do_not_disable_viewer_or_animation() {
        use Availability::*;
        let caps = Capabilities::for_platform(true, false, false, false);
        assert_eq!(caps.viewer, Available);
        assert_eq!(caps.detached_viewer, Available);
        assert_eq!(caps.animation, Available);
        assert_eq!(caps.video, MissingLibmpv);
        assert_eq!(caps.external_player, MissingExternalMpv);
        assert_eq!(caps.memory, Available);
        assert_eq!(
            Capabilities::for_platform(false, true, false, false).memory,
            Available
        );
        assert_eq!(
            Capabilities::for_platform(false, false, false, false).memory,
            UnsupportedPlatform
        );
    }

    #[test]
    fn links_and_folders_are_available_on_linux_and_windows() {
        use Availability::*;
        for (linux, windows, expected) in [
            (true, false, Available),
            (false, true, Available),
            (false, false, UnsupportedPlatform),
        ] {
            let caps = Capabilities::for_platform(linux, windows, false, false);
            assert_eq!(caps.open_link, expected);
            assert_eq!(caps.open_folder, expected);
        }
    }
}

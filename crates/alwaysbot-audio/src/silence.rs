//! Whether the system's sound output is muted or turned all the way down,
//! so a voice test or `doctor` can say why nothing is heard instead of
//! showing the bot talking as if it worked.
//!
//! Linux asks PipeWire (`wpctl get-volume @DEFAULT_AUDIO_SINK@`); a Mac
//! asks `osascript` for the volume settings. Where neither answers, nothing
//! is said: an unknown volume is not reported as a problem.

use std::process::{Command, Stdio};

/// Why the default sound output cannot be heard, if it cannot: "muted" or
/// "turned all the way down".
pub fn output_silenced() -> Option<&'static str> {
    if cfg!(target_os = "macos") {
        let text = run("osascript", &["-e", "get volume settings"])?;
        from_mac(&text)
    } else if cfg!(target_os = "linux") {
        let text = run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])?;
        from_wpctl(&text)
    } else {
        None
    }
}

/// The line to show when the output cannot be heard.
pub fn silenced_note(why: &str) -> String {
    let fix = if cfg!(target_os = "macos") {
        "turn the sound up in the menu bar or Control Center"
    } else {
        "turn the sound up in the desktop's sound settings"
    };
    format!("the computer's sound output is {why}, so the bot's voice cannot be heard; {fix}")
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `wpctl get-volume` prints "Volume: 0.40", with " [MUTED]" when muted.
fn from_wpctl(text: &str) -> Option<&'static str> {
    if text.contains("[MUTED]") {
        return Some("muted");
    }
    let volume = crate::player::volume_from_wpctl(text)?;
    (volume <= 0.0).then_some("turned all the way down")
}

/// `get volume settings` prints "output volume:79, input volume:50, alert
/// volume:100, output muted:true". The volume reads "missing value" for
/// outputs macOS cannot turn up or down, such as some HDMI ones.
fn from_mac(text: &str) -> Option<&'static str> {
    let field = |name: &str| {
        text.split(',')
            .filter_map(|part| part.split_once(':'))
            .find(|(key, _)| key.trim() == name)
            .map(|(_, value)| value.trim().to_string())
    };
    if field("output muted").as_deref() == Some("true") {
        return Some("muted");
    }
    let volume: u32 = field("output volume")?.parse().ok()?;
    (volume == 0).then_some("turned all the way down")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipewire_volume_is_read() {
        assert_eq!(from_wpctl("Volume: 0.40\n"), None);
        assert_eq!(from_wpctl("Volume: 0.40 [MUTED]\n"), Some("muted"));
        assert_eq!(
            from_wpctl("Volume: 0.00\n"),
            Some("turned all the way down")
        );
        assert_eq!(from_wpctl("nonsense"), None);
    }

    #[test]
    fn mac_volume_is_read() {
        let muted = "output volume:79, input volume:50, alert volume:100, output muted:true\n";
        assert_eq!(from_mac(muted), Some("muted"));
        let fine = "output volume:79, input volume:50, alert volume:100, output muted:false\n";
        assert_eq!(from_mac(fine), None);
        let down = "output volume:0, input volume:50, alert volume:100, output muted:false\n";
        assert_eq!(from_mac(down), Some("turned all the way down"));
        let hdmi = "output volume:missing value, input volume:missing value, \
                    alert volume:100, output muted:missing value\n";
        assert_eq!(from_mac(hdmi), None);
    }
}

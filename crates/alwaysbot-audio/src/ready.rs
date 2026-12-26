//! Which voice features can be used, each on its own.
//!
//! Voice is not all or nothing. A speech recognition model alone lets the
//! user press a key, talk and read the answer. A voice adds spoken replies,
//! a trained wake word adds hands-free use, and talking over the bot needs
//! spoken replies to talk over.

use alwaysbot_core::paths::Paths;
use alwaysbot_core::Config;

use crate::link::{speech_engine, talk_over_allowed, SpeechEngine};

/// One thing voice can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceFeature {
    /// Press a key or click, talk, and read the answer.
    PushToTalk,
    /// The bot says its replies out loud.
    SpokenReplies,
    /// Saying the wake phrase starts listening.
    HandsFree,
    /// Talking while the bot speaks stops it and it listens.
    TalkOver,
}

impl VoiceFeature {
    pub const ALL: [VoiceFeature; 4] = [
        VoiceFeature::PushToTalk,
        VoiceFeature::SpokenReplies,
        VoiceFeature::HandsFree,
        VoiceFeature::TalkOver,
    ];

    /// A short name people understand.
    pub fn label(self) -> &'static str {
        match self {
            VoiceFeature::PushToTalk => "Push-to-talk",
            VoiceFeature::SpokenReplies => "Spoken replies",
            VoiceFeature::HandsFree => "Hands-free (wake word)",
            VoiceFeature::TalkOver => "Talking over the bot",
        }
    }

    /// A stable name for the settings window.
    pub fn key(self) -> &'static str {
        match self {
            VoiceFeature::PushToTalk => "push_to_talk",
            VoiceFeature::SpokenReplies => "spoken_replies",
            VoiceFeature::HandsFree => "hands_free",
            VoiceFeature::TalkOver => "talk_over",
        }
    }
}

/// How one feature stands: what it does when ready, or what it still needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureStatus {
    pub feature: VoiceFeature,
    pub ready: bool,
    pub detail: String,
}

/// Which voice features can be used with the files and services in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceReadiness {
    /// The speech recognition model, which every other feature builds on.
    pub hearing: Result<(), String>,
    /// The engine that will speak, or what is missing for one.
    pub speaking: Result<SpeechEngine, String>,
    /// The trained wake word.
    pub wake: Result<(), String>,
    /// Whether talking over the bot can interrupt it.
    pub talk_over: Result<(), String>,
}

impl VoiceReadiness {
    /// Looks at the files and the speech server. Asking the speech server
    /// takes up to a moment when it does not run.
    pub fn check(paths: &Paths, config: &Config) -> Self {
        let speaking = speech_engine(paths, config);
        Self::from_parts(paths, config, speaking)
    }

    /// Like [`VoiceReadiness::check`], with the speech engine already
    /// settled.
    pub fn from_parts(
        paths: &Paths,
        config: &Config,
        speaking: Result<SpeechEngine, String>,
    ) -> Self {
        let stt = paths.stt_model(config);
        let hearing = if stt.exists() {
            Ok(())
        } else {
            Err(format!(
                "Needs a Whisper speech recognition model at {}. Download one \
                 (see https://docs.alwaysbot.org/voice/) or set voice.stt_model.",
                stt.display()
            ))
        };
        let wake_path = paths.wake_model(config);
        let wake = if wake_path.exists() {
            Ok(())
        } else {
            Err(format!(
                "Needs your wake word: teach it in Settings under Voice, or run \
                 `alwaysbot wake train`, to record \"{}\".",
                config.bot.wake_phrase()
            ))
        };
        let have_canceller = crate::echo::echo_canceller().is_some();
        let talk_over = match (&speaking, talk_over_allowed(&config.voice, have_canceller)) {
            (Err(_), _) => Err("Needs spoken replies first.".to_string()),
            (Ok(_), (true, _)) => Ok(()),
            (Ok(_), (false, Some(why))) => Err(why),
            (Ok(_), (false, None)) => Err("Turned off (voice.talk_over).".to_string()),
        };
        Self {
            hearing,
            speaking,
            wake,
            talk_over,
        }
    }

    /// Whether voice can start at all: the bot can hear.
    pub fn can_hear(&self) -> bool {
        self.hearing.is_ok()
    }

    /// Whether the bot can say its replies.
    pub fn can_speak(&self) -> bool {
        self.speaking.is_ok()
    }

    /// How one feature stands. Every feature but push-to-talk also needs
    /// the bot to hear, so a missing speech recognition model is named
    /// first.
    pub fn feature(&self, feature: VoiceFeature) -> FeatureStatus {
        let own: Result<String, String> = match feature {
            VoiceFeature::PushToTalk => self
                .hearing
                .clone()
                .map(|()| "Press the talk key or button, speak, and read the answer.".to_string()),
            VoiceFeature::SpokenReplies => match &self.speaking {
                Ok(SpeechEngine::Server) => Ok("Spoken by the speech server (Kokoro).".to_string()),
                Ok(SpeechEngine::Piper) => Ok("Spoken by Piper.".to_string()),
                Ok(SpeechEngine::System(voice)) => Ok(format!(
                    "Spoken by {}. For a more natural voice, {}.",
                    voice.name(),
                    if crate::piper_app::release().is_some() {
                        "download one here in Settings".to_string()
                    } else {
                        format!(
                            "install Piper (`{}`) and download a voice",
                            crate::link::piper_install()
                        )
                    }
                )),
                Err(why) => Err(why.clone()),
            },
            VoiceFeature::HandsFree => self
                .wake
                .clone()
                .map(|()| "Say the wake phrase to start talking.".to_string()),
            VoiceFeature::TalkOver => self
                .talk_over
                .clone()
                .map(|()| "Start talking while the bot speaks and it stops to listen.".to_string()),
        };
        let own = match (feature, &self.hearing, own) {
            (VoiceFeature::PushToTalk, _, own) => own,
            // Spoken replies also work for typed messages.
            (VoiceFeature::SpokenReplies, _, own) => own,
            (_, Err(_), Ok(_)) => Err("Needs push-to-talk first.".to_string()),
            (_, Err(_), Err(own)) => Err(format!("Needs push-to-talk first. Then: {own}")),
            (_, Ok(()), own) => own,
        };
        match own {
            Ok(detail) => FeatureStatus {
                feature,
                ready: true,
                detail,
            },
            Err(detail) => FeatureStatus {
                feature,
                ready: false,
                detail,
            },
        }
    }

    /// Every feature, in the order they unlock.
    pub fn features(&self) -> Vec<FeatureStatus> {
        VoiceFeature::ALL
            .iter()
            .map(|feature| self.feature(*feature))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(files: &[&str]) -> (tempfile::TempDir, Paths, Config) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths {
            home: dir.path().to_path_buf(),
        };
        std::fs::create_dir_all(dir.path().join("models")).unwrap();
        for file in files {
            std::fs::write(dir.path().join(file), b"x").unwrap();
        }
        let mut config = Config::default();
        // Nothing answers here, so only Piper can speak.
        config.voice.server.url = "http://127.0.0.1:1/v1/audio/speech".to_string();
        // The system's own voice would speak on a Mac or with espeak-ng;
        // these tests are about files.
        config.voice.system_voice = false;
        // A stand-in for the Piper program, there whenever its voice is.
        let program = dir.path().join(PIPER_PROGRAM);
        if files.contains(&PIPER) {
            std::fs::write(&program, b"").unwrap();
        }
        config.voice.piper = program.display().to_string();
        (dir, paths, config)
    }

    const WHISPER: &str = "models/ggml-base.en.bin";
    const PIPER: &str = "models/voice.onnx";
    const WAKE: &str = "wake.rpw";
    /// Windows only finds a program by one of its endings.
    const PIPER_PROGRAM: &str = if cfg!(windows) { "piper.exe" } else { "piper" };

    fn ready(readiness: &VoiceReadiness) -> Vec<VoiceFeature> {
        readiness
            .features()
            .into_iter()
            .filter(|status| status.ready)
            .map(|status| status.feature)
            .collect()
    }

    #[test]
    fn nothing_is_ready_without_files() {
        let (_dir, paths, config) = setup(&[]);
        let readiness = VoiceReadiness::check(&paths, &config);
        assert!(!readiness.can_hear());
        assert!(ready(&readiness).is_empty());
        let push = readiness.feature(VoiceFeature::PushToTalk);
        assert!(push.detail.contains("Whisper"), "{}", push.detail);
        let wake = readiness.feature(VoiceFeature::HandsFree);
        assert!(wake.detail.contains("push-to-talk"), "{}", wake.detail);
    }

    #[test]
    fn a_whisper_model_alone_unlocks_push_to_talk() {
        let (_dir, paths, config) = setup(&[WHISPER]);
        let readiness = VoiceReadiness::check(&paths, &config);
        assert!(readiness.can_hear());
        assert!(!readiness.can_speak());
        assert_eq!(ready(&readiness), vec![VoiceFeature::PushToTalk]);
        let wake = readiness.feature(VoiceFeature::HandsFree);
        assert!(wake.detail.contains("wake train"), "{}", wake.detail);
        let talk_over = readiness.feature(VoiceFeature::TalkOver);
        assert!(talk_over.detail.contains("spoken replies"));
    }

    #[test]
    fn a_voice_adds_spoken_replies_and_talking_over() {
        let (_dir, paths, config) = setup(&[WHISPER, PIPER]);
        let readiness = VoiceReadiness::check(&paths, &config);
        assert_eq!(
            ready(&readiness),
            vec![
                VoiceFeature::PushToTalk,
                VoiceFeature::SpokenReplies,
                VoiceFeature::TalkOver
            ]
        );
        assert!(readiness
            .feature(VoiceFeature::SpokenReplies)
            .detail
            .contains("Piper"));
    }

    #[test]
    fn a_piper_voice_without_the_program_does_not_speak() {
        let (dir, paths, config) = setup(&[WHISPER, PIPER]);
        std::fs::remove_file(dir.path().join(PIPER_PROGRAM)).unwrap();
        let readiness = VoiceReadiness::check(&paths, &config);
        assert_eq!(ready(&readiness), vec![VoiceFeature::PushToTalk]);
        let spoken = readiness.feature(VoiceFeature::SpokenReplies);
        assert!(spoken.detail.contains("not installed"), "{}", spoken.detail);
    }

    #[test]
    fn the_system_voice_speaks_when_nothing_else_can() {
        let (_dir, paths, config) = setup(&[WHISPER]);
        let readiness = VoiceReadiness::from_parts(
            &paths,
            &config,
            Ok(SpeechEngine::System(crate::system::SystemVoice::MacSay)),
        );
        let spoken = readiness.feature(VoiceFeature::SpokenReplies);
        assert!(spoken.ready);
        assert!(
            spoken.detail.contains("macOS system voice"),
            "{}",
            spoken.detail
        );
        assert!(
            spoken.detail.contains("For a more natural voice"),
            "{}",
            spoken.detail
        );
    }

    #[test]
    fn a_wake_word_adds_hands_free_without_a_voice() {
        let (_dir, paths, config) = setup(&[WHISPER, WAKE]);
        let readiness = VoiceReadiness::check(&paths, &config);
        assert_eq!(
            ready(&readiness),
            vec![VoiceFeature::PushToTalk, VoiceFeature::HandsFree]
        );
    }

    #[test]
    fn everything_in_place_unlocks_everything() {
        let (_dir, paths, config) = setup(&[WHISPER, PIPER, WAKE]);
        let readiness = VoiceReadiness::check(&paths, &config);
        assert_eq!(ready(&readiness), VoiceFeature::ALL.to_vec());
    }

    #[test]
    fn talking_over_can_be_turned_off() {
        let (_dir, paths, mut config) = setup(&[WHISPER, PIPER]);
        config.voice.talk_over = false;
        let readiness = VoiceReadiness::check(&paths, &config);
        let status = readiness.feature(VoiceFeature::TalkOver);
        assert!(!status.ready);
        assert!(status.detail.contains("voice.talk_over"));
    }

    #[test]
    fn a_wake_word_without_whisper_still_needs_push_to_talk() {
        let (_dir, paths, config) = setup(&[WAKE, PIPER]);
        let readiness = VoiceReadiness::check(&paths, &config);
        assert_eq!(ready(&readiness), vec![VoiceFeature::SpokenReplies]);
    }
}

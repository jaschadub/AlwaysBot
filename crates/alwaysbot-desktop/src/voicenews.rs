//! One clear word when the bot's voice stops working, and one when it
//! works again.
//!
//! Without this, a speech server that stopped answering left replies
//! silently unspoken: the text still came, so nothing looked wrong. The
//! voice link reports each change ([`VoiceNews`]); this keeps what the user
//! was told, so a loss is said once, not at every reply or settings save,
//! and "back" is only said after a loss was.
//!
//! The words are shown in the face or pet bubble and the chat, never
//! spoken, once nothing else is going on.

use alwaysbot_audio::VoiceNews;

/// What was said about the voice, kept across engine restarts.
#[derive(Debug, Default)]
pub struct Told {
    /// The loss last shown, while the voice has not come back.
    lost: Option<String>,
    /// What is still to be shown.
    pending: Option<String>,
    /// The pending line is about a loss.
    pending_lost: Option<String>,
}

impl Told {
    /// Takes what the voice link reported, oldest first.
    pub fn hear(&mut self, news: Vec<VoiceNews>) {
        for news in news {
            match news {
                VoiceNews::Lost(text) => {
                    if self.lost.as_ref() == Some(&text) {
                        // Said already; after a settings save the voice
                        // link starts again and finds it still missing.
                        self.pending = None;
                        self.pending_lost = None;
                        continue;
                    }
                    self.pending = Some(text.clone());
                    self.pending_lost = Some(text);
                }
                VoiceNews::StandIn { why, voice } => {
                    self.lost = None;
                    self.pending_lost = None;
                    self.pending = Some(format!(
                        "My usual voice stopped working ({why}), so {voice} speaks for me now."
                    ));
                }
                VoiceNews::Back(name) => self.back(Some(&name)),
            }
        }
    }

    /// The voice speaks, as the link found at its start. Worth a word only
    /// when its loss was told.
    pub fn speaking(&mut self) {
        self.back(None);
    }

    fn back(&mut self, name: Option<&str>) {
        if self.pending_lost.take().is_some() {
            // Gone and back before the user heard of it: nothing to say.
            self.pending = None;
        }
        if self.lost.take().is_some() {
            self.pending = Some(match name {
                Some(name) => format!("My voice is back ({name}). I'll say my replies again."),
                None => "My voice is back. I'll say my replies again.".to_string(),
            });
        }
    }

    /// The line to show now, if any, remembered as shown.
    pub fn next_line(&mut self) -> Option<String> {
        let line = self.pending.take()?;
        if let Some(lost) = self.pending_lost.take() {
            self.lost = Some(lost);
        }
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lost() -> VoiceNews {
        VoiceNews::Lost("I can't speak right now.".to_string())
    }

    #[test]
    fn a_loss_is_said_once_and_its_end_once() {
        let mut told = Told::default();
        told.hear(vec![lost()]);
        assert_eq!(
            told.next_line().as_deref(),
            Some("I can't speak right now.")
        );
        assert_eq!(told.next_line(), None);
        // A settings save starts the voice again, still without a voice.
        told.hear(vec![lost()]);
        assert_eq!(told.next_line(), None);

        told.hear(vec![VoiceNews::Back("the speech server".to_string())]);
        let back = told.next_line().unwrap();
        assert!(back.contains("back (the speech server)"), "{back}");
        told.hear(vec![VoiceNews::Back("Piper".to_string())]);
        assert_eq!(told.next_line(), None);

        // Lost again later: said again.
        told.hear(vec![lost()]);
        assert!(told.next_line().is_some());
    }

    #[test]
    fn gone_and_back_before_it_was_shown_says_nothing() {
        let mut told = Told::default();
        told.hear(vec![lost(), VoiceNews::Back("Piper".to_string())]);
        assert_eq!(told.next_line(), None);
    }

    #[test]
    fn a_restart_that_finds_the_voice_says_it_is_back() {
        let mut told = Told::default();
        told.speaking();
        assert_eq!(told.next_line(), None, "never lost");
        told.hear(vec![lost()]);
        told.next_line();
        told.speaking();
        assert!(told.next_line().unwrap().starts_with("My voice is back."));
    }

    #[test]
    fn a_voice_standing_in_is_named() {
        let mut told = Told::default();
        told.hear(vec![VoiceNews::StandIn {
            why: "the speech server did not answer".to_string(),
            voice: "espeak-ng".to_string(),
        }]);
        let line = told.next_line().unwrap();
        assert!(line.contains("espeak-ng speaks for me now"), "{line}");
    }
}

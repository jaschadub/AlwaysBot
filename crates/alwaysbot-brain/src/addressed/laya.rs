//! Laya (github.com/NandhaKishorM/laya, Apache-2.0), a small model that
//! picks an answer from a list in one pass, tuned to tell talk meant for
//! the bot from talk in the room. It runs inside this program on the
//! processor, so the check needs no model server.
//!
//! Its folder (`overheard_model` under `[voice]`) holds `model.onnx`,
//! `tokenizer.json` and `question.json`: the question it was tuned on, as
//! tokens before and after the heard line, and where its two answers ("the
//! assistant", "another person") stand among them.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use alwaysbot_core::addressed;
use rten::Model;
use rten_tensor::prelude::*;
use rten_tensor::NdTensor;
use tokenizers::Tokenizer;

/// The bot's name in the lines it was tuned on.
const TUNED_NAME: &str = "Nova";

#[derive(serde::Deserialize)]
struct Question {
    pre: Vec<i32>,
    post: Vec<i32>,
    markers: [i32; 2],
}

struct Loaded {
    model: Model,
    tokenizer: Tokenizer,
    question: Question,
}

impl Loaded {
    fn from(dir: &Path) -> Result<Self, String> {
        let file = |name: &str| dir.join(name);
        let failed = |name: &str, why: String| format!("{}: {why}", file(name).display());
        let question = std::fs::read_to_string(file("question.json"))
            .map_err(|e| failed("question.json", e.to_string()))?;
        Ok(Self {
            question: serde_json::from_str(&question)
                .map_err(|e| failed("question.json", e.to_string()))?,
            tokenizer: Tokenizer::from_file(file("tokenizer.json"))
                .map_err(|e| failed("tokenizer.json", e.to_string()))?,
            model: Model::load_file(file("model.onnx"))
                .map_err(|e| failed("model.onnx", e.to_string()))?,
        })
    }

    /// How likely `text` was said to the bot, from 0 to 1.
    fn for_bot(&self, text: &str) -> Result<f32, String> {
        let encoded = self
            .tokenizer
            .encode(text, false)
            .map_err(|e| e.to_string())?;
        let middle = encoded.get_ids().iter().map(|id| *id as i32);
        let question = &self.question;
        let ids: Vec<i32> = question
            .pre
            .iter()
            .copied()
            .chain(middle)
            .chain(question.post.iter().copied())
            .collect();
        let ids = NdTensor::from_data([1, ids.len()], ids);
        let markers = NdTensor::from_data([1, 2], question.markers.to_vec());
        let node = |name: &str| self.model.node_id(name).map_err(|e| e.to_string());
        let inputs = vec![
            (node("input_ids")?, ids.view().into()),
            (node("markers")?, markers.view().into()),
        ];
        let [scores] = self
            .model
            .run_n(inputs, [node("logits")?], None)
            .map_err(|e| e.to_string())?;
        let scores: NdTensor<f32, 2> = scores.try_into().map_err(|e| format!("{e:?}"))?;
        if scores.shape() != [1, 2] {
            return Err("the model gave no two scores".to_string());
        }
        Ok(1.0 / (1.0 + (scores[[0, 1]] - scores[[0, 0]]).exp()))
    }
}

/// The tuned model in a folder, loaded when it is first needed.
#[derive(Clone)]
pub struct Laya {
    dir: PathBuf,
    loaded: Arc<OnceLock<Result<Loaded, String>>>,
}

impl Laya {
    pub fn at(dir: PathBuf) -> Self {
        Self {
            dir,
            loaded: Arc::new(OnceLock::new()),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Runs `f` with the model, off the async threads: loading takes about
    /// a second, a check a tenth of one.
    async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Loaded) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let this = self.clone();
        tokio::task::spawn_blocking(move || {
            match this.loaded.get_or_init(|| Loaded::from(&this.dir)) {
                Ok(loaded) => f(loaded),
                Err(e) => Err(e.clone()),
            }
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Loads the model and runs it once.
    pub async fn warm(&self) -> Result<(), String> {
        let text = framed(TUNED_NAME, None, "Is this a test?");
        self.with(move |loaded| loaded.for_bot(&text).map(|_| ()))
            .await
    }

    /// Whether `heard` was said to the bot, after it said `last_reply`.
    pub async fn said_to_bot(
        &self,
        bot_name: &str,
        last_reply: Option<&str>,
        heard: &str,
    ) -> Result<bool, String> {
        let text = framed(bot_name, last_reply, heard);
        self.with(move |loaded| loaded.for_bot(&text))
            .await
            .map(|p| p >= 0.5)
    }
}

/// The bot's last answer and the heard line, worded as in the lines the
/// model was tuned on, with the bot's name as the one it knows.
fn framed(bot_name: &str, last_reply: Option<&str>, heard: &str) -> String {
    let name = bot_name.trim();
    let named = |text: &str| {
        if name.is_empty() {
            text.to_string()
        } else {
            text.replace(name, TUNED_NAME)
        }
    };
    let heard = format!("Microphone heard: \"{}\"", named(heard.trim()));
    match addressed::shortened(last_reply) {
        Some(reply) => format!("{TUNED_NAME} said: \"{}\"\n{heard}", named(&reply)),
        None => heard,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_worded_as_it_was_tuned() {
        assert_eq!(
            framed("Pixel", Some(" It is late. "), "Is Pixel always right? "),
            "Nova said: \"It is late.\"\nMicrophone heard: \"Is Nova always right?\""
        );
        assert_eq!(framed("", None, "Hi"), "Microphone heard: \"Hi\"");
    }

    #[tokio::test]
    async fn a_missing_model_is_an_error_not_an_answer() {
        let dir = tempfile::tempdir().unwrap();
        let laya = Laya::at(dir.path().to_path_buf());
        let error = laya.warm().await.unwrap_err();
        assert!(error.contains("question.json"), "{error}");
        assert!(laya.said_to_bot("Nova", None, "Hi").await.is_err());
    }
}

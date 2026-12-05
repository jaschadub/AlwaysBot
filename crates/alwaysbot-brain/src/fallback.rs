//! Tries a second brain when the first cannot be reached.

use async_trait::async_trait;
use tokio::sync::mpsc::UnboundedSender;

use crate::{Brain, BrainError, BrainRequest};

pub struct FallbackBrain {
    primary: Box<dyn Brain>,
    secondary: Box<dyn Brain>,
}

impl FallbackBrain {
    pub fn new(primary: Box<dyn Brain>, secondary: Box<dyn Brain>) -> Self {
        Self { primary, secondary }
    }
}

#[async_trait]
impl Brain for FallbackBrain {
    fn name(&self) -> &str {
        self.primary.name()
    }

    /// Only an unreachable primary triggers the fallback. A primary that
    /// answered with an error keeps its error: a policy denial from Symbiont
    /// must not be retried on a brain without policies.
    async fn reply(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<String, BrainError> {
        match self.primary.reply(request, sink).await {
            Err(BrainError::Unavailable { .. }) => self.secondary.reply(request, sink).await,
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::unbounded_channel;

    struct Fixed(&'static str, Result<&'static str, fn() -> BrainError>);

    #[async_trait]
    impl Brain for Fixed {
        fn name(&self) -> &str {
            self.0
        }

        async fn reply(
            &self,
            _request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            match &self.1 {
                Ok(text) => {
                    let _ = sink.send((*text).to_string());
                    Ok((*text).to_string())
                }
                Err(make) => Err(make()),
            }
        }
    }

    fn request() -> BrainRequest {
        BrainRequest {
            system: String::new(),
            history: Vec::new(),
            user: "hi".to_string(),
        }
    }

    #[tokio::test]
    async fn falls_back_only_when_unreachable() {
        let (tx, mut rx) = unbounded_channel();

        let brain = FallbackBrain::new(
            Box::new(Fixed("a", Err(|| BrainError::unavailable("a", "down")))),
            Box::new(Fixed("b", Ok("from b"))),
        );
        assert_eq!(brain.reply(&request(), &tx).await.unwrap(), "from b");
        assert_eq!(rx.recv().await.unwrap(), "from b");

        let brain = FallbackBrain::new(
            Box::new(Fixed("a", Err(|| BrainError::failed("a", "denied")))),
            Box::new(Fixed("b", Ok("from b"))),
        );
        assert!(matches!(
            brain.reply(&request(), &tx).await,
            Err(BrainError::Failed { .. })
        ));
    }
}

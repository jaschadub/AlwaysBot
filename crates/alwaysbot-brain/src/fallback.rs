//! Tries a second brain when the first cannot be reached.

use alwaysbot_core::config::CloudFallback;
use async_trait::async_trait;
use futures_util::future::BoxFuture;
use tokio::sync::mpsc::UnboundedSender;

use crate::{Answer, Brain, BrainError, BrainRequest};

pub struct FallbackBrain {
    primary: Box<dyn Brain>,
    secondary: Box<dyn Brain>,
    /// What the secondary may be sent. Anything but `Everything` is for a
    /// secondary in the cloud behind a primary that is not.
    handoff: CloudFallback,
    /// Added to the label of an answer the secondary gave, such as
    /// "Home GPU unavailable".
    aside: Option<String>,
}

impl FallbackBrain {
    /// A fallback that gets the whole request.
    pub fn new(primary: Box<dyn Brain>, secondary: Box<dyn Brain>) -> Self {
        Self {
            primary,
            secondary,
            handoff: CloudFallback::Everything,
            aside: None,
        }
    }

    /// Says why the secondary answered, on the label of its answers.
    pub fn with_aside(mut self, aside: impl Into<String>) -> Self {
        self.aside = Some(aside.into());
        self
    }

    /// Limits what the secondary is sent; see [`CloudFallback`].
    pub fn with_handoff(mut self, handoff: CloudFallback) -> Self {
        self.handoff = handoff;
        self
    }

    /// Hands the request to the secondary, or as much of it as it may see.
    /// `unreachable` is the primary's error, kept when nothing may be sent.
    async fn hand_on(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
        unreachable: BrainError,
    ) -> Result<Answer, BrainError> {
        let refuse = |why: &str| match &unreachable {
            BrainError::Unavailable { brain, reason } => BrainError::Unavailable {
                brain: brain.clone(),
                reason: format!("{reason}; {why}"),
            },
            _ => BrainError::failed(self.primary.name(), why),
        };
        // With neither there, the one the user chose is the one to name.
        let neither = |error: BrainError| match error {
            BrainError::Unavailable { reason, .. } => refuse(&format!(
                "the {} fallback is not reachable either ({reason})",
                self.secondary.name()
            )),
            error => error,
        };
        match self.handoff {
            CloudFallback::Everything => {
                self.secondary.answer(request, sink).await.map_err(neither)
            }
            CloudFallback::Never => Err(refuse(&format!(
                "the {} fallback runs in the cloud and brain.cloud_fallback is \"never\"",
                self.secondary.name()
            ))),
            CloudFallback::JustTheQuestion => match &request.question_only {
                Some(question) => {
                    let mut answer = self
                        .secondary
                        .answer(question, sink)
                        .await
                        .map_err(neither)?;
                    answer.origin.question_only = true;
                    Ok(answer)
                }
                None => Err(refuse(&format!(
                    "this needs your memory, so it is not sent to the {} fallback in the cloud",
                    self.secondary.name()
                ))),
            },
        }
    }
}

#[async_trait]
impl Brain for FallbackBrain {
    fn name(&self) -> &str {
        self.primary.name()
    }

    fn reach(&self) -> alwaysbot_core::reach::Reach {
        self.primary.reach()
    }

    fn can_start_early(&self) -> bool {
        self.primary.can_start_early()
    }

    /// On the primary alone: the secondary may be in the cloud, or act.
    async fn start_early(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<Answer, BrainError> {
        self.primary.start_early(request, sink).await
    }

    fn get_ready(&self, request: &BrainRequest) -> Option<BoxFuture<'static, ()>> {
        self.primary.get_ready(request)
    }

    async fn reply(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<String, BrainError> {
        self.answer(request, sink).await.map(|answer| answer.text)
    }

    /// Only an unreachable primary triggers the fallback. A primary that
    /// answered with an error keeps its error: a policy denial from Symbiont
    /// must not be retried on a brain without policies.
    async fn answer(
        &self,
        request: &BrainRequest,
        sink: &UnboundedSender<String>,
    ) -> Result<Answer, BrainError> {
        match self.primary.answer(request, sink).await {
            Err(unreachable @ BrainError::Unavailable { .. }) => {
                let mut answer = self.hand_on(request, sink, unreachable).await?;
                answer.origin.asides.extend(self.aside.clone());
                Ok(answer)
            }
            other => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alwaysbot_core::reach::Reach;
    use std::sync::Mutex;
    use tokio::sync::mpsc::unbounded_channel;

    struct Fixed {
        name: &'static str,
        reach: Reach,
        result: Result<&'static str, fn() -> BrainError>,
        seen: Mutex<Vec<BrainRequest>>,
    }

    fn fixed(
        name: &'static str,
        reach: Reach,
        result: Result<&'static str, fn() -> BrainError>,
    ) -> Box<Fixed> {
        Box::new(Fixed {
            name,
            reach,
            result,
            seen: Mutex::new(Vec::new()),
        })
    }

    #[async_trait]
    impl Brain for Fixed {
        fn name(&self) -> &str {
            self.name
        }

        fn reach(&self) -> Reach {
            self.reach
        }

        async fn reply(
            &self,
            request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            self.seen.lock().unwrap().push(request.clone());
            match &self.result {
                Ok(text) => {
                    let _ = sink.send((*text).to_string());
                    Ok((*text).to_string())
                }
                Err(make) => Err(make()),
            }
        }
    }

    /// Lets a test look at what a brain it handed over was sent.
    struct Shared(std::sync::Arc<Fixed>);

    #[async_trait]
    impl Brain for Shared {
        fn name(&self) -> &str {
            self.0.name()
        }
        fn reach(&self) -> Reach {
            self.0.reach()
        }
        async fn reply(
            &self,
            request: &BrainRequest,
            sink: &UnboundedSender<String>,
        ) -> Result<String, BrainError> {
            self.0.reply(request, sink).await
        }
    }

    fn down() -> BrainError {
        BrainError::unavailable("local", "connection refused")
    }

    fn request() -> BrainRequest {
        BrainRequest {
            system: "You are Pixel. What you remember: the user's name is Sam.".to_string(),
            history: Vec::new(),
            user: "hi".to_string(),
            question_only: Some(Box::new(BrainRequest {
                system: "You are Pixel.".to_string(),
                user: "hi".to_string(),
                ..Default::default()
            })),
            self_report: false,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn falls_back_only_when_unreachable() {
        let (tx, mut rx) = unbounded_channel();

        let brain = FallbackBrain::new(
            fixed("a", Reach::ThisComputer, Err(down)),
            fixed("b", Reach::MyServer, Ok("from b")),
        );
        let answer = brain.answer(&request(), &tx).await.unwrap();
        assert_eq!(answer.text, "from b");
        assert_eq!(answer.origin.brain, "b");
        assert_eq!(answer.origin.reach, Reach::MyServer);
        assert!(!answer.origin.question_only);
        assert_eq!(rx.recv().await.unwrap(), "from b");

        let brain = FallbackBrain::new(
            fixed(
                "a",
                Reach::ThisComputer,
                Err(|| BrainError::failed("a", "denied")),
            ),
            fixed("b", Reach::MyServer, Ok("from b")),
        );
        assert!(matches!(
            brain.reply(&request(), &tx).await,
            Err(BrainError::Failed { .. })
        ));
    }

    #[tokio::test]
    async fn with_neither_there_the_first_is_the_one_named() {
        let (tx, _rx) = unbounded_channel();
        let brain = FallbackBrain::new(
            fixed(
                "Home GPU",
                Reach::MyServer,
                Err(|| BrainError::unavailable("Home GPU", "no route")),
            ),
            fixed(
                "direct",
                Reach::ThisComputer,
                Err(|| BrainError::unavailable("direct", "nothing is listening")),
            ),
        );
        let error = brain.answer(&request(), &tx).await.unwrap_err().to_string();
        assert!(
            error.starts_with("Home GPU is not reachable: no route; the direct fallback"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn the_primary_names_itself_when_it_answers() {
        let (tx, _rx) = unbounded_channel();
        let brain = FallbackBrain::new(
            fixed("a", Reach::ThisComputer, Ok("from a")),
            fixed("b", Reach::Cloud, Ok("from b")),
        )
        .with_handoff(CloudFallback::JustTheQuestion);
        let answer = brain.answer(&request(), &tx).await.unwrap();
        assert_eq!(answer.origin.brain, "a");
        assert_eq!(answer.origin.reach, Reach::ThisComputer);
    }

    #[tokio::test]
    async fn a_cloud_fallback_gets_just_the_question() {
        let (tx, _rx) = unbounded_channel();
        let cloud = std::sync::Arc::new(*fixed("cloud", Reach::Cloud, Ok("hello")));
        let brain = FallbackBrain::new(
            fixed("local", Reach::ThisComputer, Err(down)),
            Box::new(Shared(cloud.clone())),
        )
        .with_handoff(CloudFallback::JustTheQuestion);

        let answer = brain.answer(&request(), &tx).await.unwrap();
        assert_eq!(answer.origin.reach, Reach::Cloud);
        assert!(answer.origin.question_only);
        let seen = cloud.seen.lock().unwrap();
        assert_eq!(seen[0].system, "You are Pixel.");
        assert!(!seen[0].system.contains("Sam"));
    }

    #[tokio::test]
    async fn a_request_with_no_plain_version_never_reaches_the_cloud() {
        let (tx, _rx) = unbounded_channel();
        let cloud = std::sync::Arc::new(*fixed("cloud", Reach::Cloud, Ok("hello")));
        let brain = FallbackBrain::new(
            fixed("local", Reach::ThisComputer, Err(down)),
            Box::new(Shared(cloud.clone())),
        )
        .with_handoff(CloudFallback::JustTheQuestion);
        let mut summary = request();
        summary.question_only = None;
        let error = brain.reply(&summary, &tx).await.unwrap_err();
        assert!(matches!(error, BrainError::Unavailable { .. }));
        assert!(error.to_string().contains("connection refused"), "{error}");
        assert!(cloud.seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn never_sends_nothing_to_the_cloud() {
        let (tx, _rx) = unbounded_channel();
        let cloud = std::sync::Arc::new(*fixed("cloud", Reach::Cloud, Ok("hello")));
        let brain = FallbackBrain::new(
            fixed("local", Reach::ThisComputer, Err(down)),
            Box::new(Shared(cloud.clone())),
        )
        .with_handoff(CloudFallback::Never);
        let error = brain.reply(&request(), &tx).await.unwrap_err();
        assert!(error.to_string().contains("\"never\""), "{error}");
        assert!(cloud.seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn everything_sends_the_whole_request() {
        let (tx, _rx) = unbounded_channel();
        let cloud = std::sync::Arc::new(*fixed("cloud", Reach::Cloud, Ok("hello")));
        let brain = FallbackBrain::new(
            fixed("local", Reach::ThisComputer, Err(down)),
            Box::new(Shared(cloud.clone())),
        )
        .with_handoff(CloudFallback::Everything);
        let answer = brain.answer(&request(), &tx).await.unwrap();
        assert!(!answer.origin.question_only);
        assert!(cloud.seen.lock().unwrap()[0].system.contains("Sam"));
    }
}

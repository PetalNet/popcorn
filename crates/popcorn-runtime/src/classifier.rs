use crate::{Result, RuntimeError};
use async_trait::async_trait;
use popcorn_core::{AvailabilityOffer, PopcornErrorCode, WorkloadKind};

#[derive(PartialEq, Eq, Debug, serde::Deserialize, serde::Serialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum PolicyVerdict {
    Allow,
    Reject { category: String, reason: String },
}
#[async_trait]
pub trait PolicyClassifier: Send + Sync {
    fn is_enabled(&self) -> bool;
    /// Media classifiers receive base64 images and hex-encoded WAV input.
    fn supports_workload(&self, kind: WorkloadKind) -> bool {
        matches!(
            kind,
            WorkloadKind::ChatCompletions | WorkloadKind::Embeddings
        )
    }
    async fn evaluate(&self, text: &str) -> Result<PolicyVerdict>;
    async fn enforce(&self, text: &str) -> Result<()> {
        match self.evaluate(text).await? {
            PolicyVerdict::Allow => Ok(()),
            PolicyVerdict::Reject { .. } => {
                Err(RuntimeError::Code(PopcornErrorCode::PolicyRejected))
            }
        }
    }
    fn apply_to_offer(&self, offer: &mut AvailabilityOffer) {
        offer.policy_filtered |= self.is_enabled() && self.supports_workload(offer.workload_kind)
    }
}
#[derive(Default)]
pub struct DisabledClassifier;
#[async_trait]
impl PolicyClassifier for DisabledClassifier {
    fn is_enabled(&self) -> bool {
        false
    }
    async fn evaluate(&self, _: &str) -> Result<PolicyVerdict> {
        Ok(PolicyVerdict::Allow)
    }
}
pub struct KeywordRuleClassifier {
    pub rules: Vec<(String, String)>,
}
#[async_trait]
impl PolicyClassifier for KeywordRuleClassifier {
    fn is_enabled(&self) -> bool {
        true
    }
    async fn evaluate(&self, text: &str) -> Result<PolicyVerdict> {
        let text = text.to_lowercase();
        for (keyword, category) in &self.rules {
            if text.contains(&keyword.to_lowercase()) {
                return Ok(PolicyVerdict::Reject {
                    category: category.clone(),
                    reason: "local keyword rule".into(),
                });
            }
        }
        Ok(PolicyVerdict::Allow)
    }
}
/// Trusted, volatile-only sidecar. POST {"text": ...} returns a PolicyVerdict.
pub struct LocalHttpClassifier {
    client: reqwest::Client,
    url: reqwest::Url,
}
impl LocalHttpClassifier {
    pub fn new(url: &str) -> Result<Self> {
        let url = reqwest::Url::parse(url)
            .map_err(|_| RuntimeError::Invalid("invalid classifier URL"))?;
        if url.scheme() != "http" || url.host_str() != Some("127.0.0.1") {
            return Err(RuntimeError::Invalid("classifier must use loopback"));
        }
        Ok(Self {
            client: crate::local_client()?,
            url,
        })
    }
}
#[async_trait]
impl PolicyClassifier for LocalHttpClassifier {
    fn is_enabled(&self) -> bool {
        true
    }
    async fn evaluate(&self, text: &str) -> Result<PolicyVerdict> {
        Ok(self
            .client
            .post(self.url.clone())
            .timeout(std::time::Duration::from_secs(3))
            .json(&serde_json::json!({"text":text}))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?)
    }
}

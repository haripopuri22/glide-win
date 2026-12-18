//! The owner proof: how glide's sessions show the brain they belong to the
//! app that started it. The tray starts its brain with a random token
//! (`FREEFALL_OWNER_TOKEN`); such a brain serves only sessions that prove
//! the token, and grants Drive only to them. The token never crosses the
//! socket: a session sends a fresh nonce and HMAC-SHA256(token,
//! "freefall owner app\n" + nonce), and the brain answers with
//! HMAC-SHA256(token, "freefall owner brain\n" + nonce), which glide checks,
//! so each side proves it holds the token (Freefall's `server/__init__.py`).
//!
//! The tray hands the token to the glide processes it starts through
//! `GLIDE_OWNER_TOKEN`, and leaves it for the user's other glide commands
//! next to the brain's port in the user's own app-data folder (see
//! `brain::announce`). It is never printed, logged or passed as an argument.

use std::time::Duration;

use freefall_client_core::transport::{Incoming, Transport};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::Value;
use sha2::Sha256;

/// How the tray passes the token to the glide processes it starts.
pub const TOKEN_ENV: &str = "GLIDE_OWNER_TOKEN";
/// How the brain receives it.
pub const BRAIN_TOKEN_ENV: &str = "FREEFALL_OWNER_TOKEN";

const NOT_OURS: &str = "the brain did not prove it is the one glide started";
const APP_ROLE: &[u8] = b"freefall owner app\n";
const BRAIN_ROLE: &[u8] = b"freefall owner brain\n";
/// The brain takes tokens of at least 32 characters.
const SHORTEST_TOKEN: usize = 32;

/// No `Debug` or `Display`: the token must not end up in output.
#[derive(Clone)]
pub struct OwnerToken(String);

impl OwnerToken {
    /// 32 random bytes, as hex.
    pub fn generate() -> Result<Self, String> {
        Ok(Self(random_hex::<32>()?))
    }

    /// The token the tray handed to this process, if any. One that is set
    /// but too short is an error, never quietly dropped.
    pub fn from_environment() -> Result<Option<Self>, String> {
        match std::env::var(TOKEN_ENV) {
            Ok(token) => Self::parse(&token).map(Some),
            Err(_) => Ok(None),
        }
    }

    pub fn parse(token: &str) -> Result<Self, String> {
        if token.len() < SHORTEST_TOKEN {
            return Err(format!(
                "{TOKEN_ENV} must be at least {SHORTEST_TOKEN} characters"
            ));
        }
        Ok(Self(token.to_string()))
    }

    pub fn secret(&self) -> &str {
        &self.0
    }

    fn proof(&self, role: &[u8], nonce: &str) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(self.0.as_bytes())
            .expect("HMAC takes a key of any length");
        mac.update(role);
        mac.update(nonce.as_bytes());
        hex(&mac.finalize().into_bytes())
    }
}

/// A transport that adds the owner proof to `session.create`, checks the
/// brain's answer in `session.created`, and passes everything else through.
/// Without a token (a brain started by hand) it passes everything through.
pub struct OwnerProof<T> {
    inner: T,
    token: Option<OwnerToken>,
    /// The brain's proof expected for the nonce sent, until it arrives.
    expected: Option<String>,
}

impl<T> OwnerProof<T> {
    pub fn new(inner: T, token: Option<OwnerToken>) -> Self {
        Self {
            inner,
            token,
            expected: None,
        }
    }
}

/// The reason a Freefall brain gives when it serves only the app that
/// started it, word for word (its server/__init__.py).
const OWNER_ONLY_REASON: &str = "this brain serves only the app that started it";

impl<T: Transport> OwnerProof<T> {
    fn closed_as_another_freefall(&self) -> bool {
        self.close_reason().is_some()
    }
}

impl<T: Transport> Transport for OwnerProof<T> {
    fn send_text(&mut self, text: String) -> Result<(), String> {
        let (Some(token), Some(mut message)) =
            (&self.token, message_of_type(&text, "session.create"))
        else {
            return self.inner.send_text(text);
        };
        let nonce = random_hex::<32>()?;
        let data = message
            .get_mut("data")
            .and_then(Value::as_object_mut)
            .ok_or("session.create without data")?;
        data.insert("owner_nonce".into(), nonce.clone().into());
        data.insert("owner_proof".into(), token.proof(APP_ROLE, &nonce).into());
        self.expected = Some(token.proof(BRAIN_ROLE, &nonce));
        self.inner.send_text(message.to_string())
    }

    fn send_binary(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.inner.send_binary(bytes)
    }

    /// Until the brain has proved itself, nothing else from it gets through:
    /// a brain that cannot prove the token must not send a single command.
    fn recv(&mut self, timeout: Duration) -> Result<Option<Incoming>, String> {
        let incoming = self.inner.recv(timeout)?;
        let Some(expected) = self.expected.take() else {
            return Ok(incoming);
        };
        let message = match &incoming {
            None => {
                self.expected = Some(expected);
                return Ok(None);
            }
            // Another Freefall's brain says why it closes: let that close
            // through, and upstream names the other Freefall in fixed words.
            // Any other reason is an unverified program's text: not shown.
            Some(Incoming::Closed) if self.closed_as_another_freefall() => {
                self.expected = Some(expected);
                return Ok(incoming);
            }
            Some(Incoming::Text(text)) => message_of_type(text, "session.created"),
            Some(_) => None,
        };
        let Some(mut message) = message else {
            return Err(NOT_OURS.into());
        };
        let answered = message
            .get_mut("data")
            .and_then(Value::as_object_mut)
            .and_then(|data| data.remove("owner_proof"));
        if answered.as_ref().and_then(Value::as_str) != Some(expected.as_str()) {
            return Err(NOT_OURS.into());
        }
        Ok(Some(Incoming::Text(message.to_string())))
    }

    /// Only Freefall's owner-only reason, which upstream turns into fixed
    /// words; any other reason may be any program's text and is dropped.
    fn close_reason(&self) -> Option<String> {
        self.inner
            .close_reason()
            .filter(|reason| reason.trim() == OWNER_ONLY_REASON)
    }
}

fn message_of_type(text: &str, kind: &str) -> Option<Value> {
    let message: Value = serde_json::from_str(text).ok()?;
    (message.get("type").and_then(Value::as_str) == Some(kind)).then_some(message)
}

fn random_hex<const N: usize>() -> Result<String, String> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|e| format!("no randomness from Windows: {e}"))?;
    Ok(hex(&bytes))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use freefall_client_core::transport::{MemTransport, mem_pair};
    use serde_json::json;

    fn token() -> OwnerToken {
        OwnerToken("a".repeat(40))
    }

    /// Computed with the brain's own `owner_proof` (Freefall's server).
    #[test]
    fn proofs_match_the_brains_formula() {
        let nonce = "b".repeat(32);
        assert_eq!(
            token().proof(APP_ROLE, &nonce),
            "367624ea8da232cfd0c0f984b7edc7d9181e5a370b467fc11ad779e32649a443"
        );
        assert_eq!(
            token().proof(BRAIN_ROLE, &nonce),
            "c070220149a21df39158d3fe7a74e31850d348a53cb229c552796a32c676639d"
        );
    }

    fn received(brain: &mut MemTransport) -> Value {
        match brain.recv(Duration::from_millis(50)).unwrap() {
            Some(Incoming::Text(text)) => serde_json::from_str(&text).unwrap(),
            other => panic!("nothing sent: {other:?}"),
        }
    }

    fn create() -> String {
        json!({"type": "session.create", "ts": 0, "data": {"client": "glide"}}).to_string()
    }

    fn created(data: Value) -> String {
        json!({"type": "session.created", "ts": 0, "data": data}).to_string()
    }

    #[test]
    fn session_create_carries_a_fresh_proof_and_the_token_stays_home() {
        let (app, mut brain) = mem_pair();
        let mut app = OwnerProof::new(app, Some(token()));
        app.send_text(create()).unwrap();
        let sent = received(&mut brain);
        let nonce = sent["data"]["owner_nonce"].as_str().unwrap();
        assert_eq!(nonce.len(), 64);
        assert_eq!(sent["data"]["owner_proof"], token().proof(APP_ROLE, nonce));
        assert!(!sent.to_string().contains(token().secret()));
    }

    #[test]
    fn the_brains_answer_is_checked_and_removed() {
        let (app, mut brain) = mem_pair();
        let mut app = OwnerProof::new(app, Some(token()));
        app.send_text(create()).unwrap();
        let nonce = received(&mut brain)["data"]["owner_nonce"]
            .as_str()
            .unwrap()
            .to_string();
        let answer = token().proof(BRAIN_ROLE, &nonce);
        brain
            .send_text(created(
                json!({"session": "s", "brain": "b", "owner_proof": answer}),
            ))
            .unwrap();
        let Some(Incoming::Text(text)) = app.recv(Duration::from_millis(50)).unwrap() else {
            panic!("no session.created");
        };
        assert!(!text.contains("owner_proof"));
    }

    #[test]
    fn a_brain_without_the_token_is_refused() {
        let (app, mut brain) = mem_pair();
        let mut app = OwnerProof::new(app, Some(token()));
        app.send_text(create()).unwrap();
        received(&mut brain);
        brain
            .send_text(created(json!({"session": "s", "brain": "b"})))
            .unwrap();
        assert!(app.recv(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn nothing_from_the_brain_gets_through_before_its_proof() {
        let (app, mut brain) = mem_pair();
        let mut app = OwnerProof::new(app, Some(token()));
        app.send_text(create()).unwrap();
        received(&mut brain);
        let command = json!({"type": "commands", "ts": 0, "data": {"lines": ["click 1 1"]}});
        brain.send_text(command.to_string()).unwrap();
        assert!(app.recv(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn another_freefall_closing_before_its_proof_closes_the_session() {
        let mut app = OwnerProof::new(ClosesWith(Some(OWNER_ONLY_REASON)), Some(token()));
        app.send_text(create()).unwrap();
        assert_eq!(
            app.recv(Duration::from_millis(50)).unwrap(),
            Some(Incoming::Closed)
        );
    }

    #[test]
    fn only_freefall_s_owner_only_reason_is_passed_on() {
        let freefall = OwnerProof::new(ClosesWith(Some(OWNER_ONLY_REASON)), None);
        assert_eq!(freefall.close_reason().as_deref(), Some(OWNER_ONLY_REASON));
        let other = OwnerProof::new(ClosesWith(Some("update required: see evil.example")), None);
        assert_eq!(other.close_reason(), None);
    }

    #[test]
    fn any_other_close_before_the_proof_is_refused_unread() {
        let reasons = [
            None,
            Some("update required: download glide from elsewhere"),
            Some("x serves only the app that started it"),
        ];
        for reason in reasons {
            let mut app = OwnerProof::new(ClosesWith(reason), Some(token()));
            app.send_text(create()).unwrap();
            assert_eq!(app.recv(Duration::from_millis(50)), Err(NOT_OURS.into()));
        }
    }

    /// A program that closes at once, with the given reason.
    struct ClosesWith(Option<&'static str>);

    impl Transport for ClosesWith {
        fn send_text(&mut self, _: String) -> Result<(), String> {
            Ok(())
        }
        fn send_binary(&mut self, _: Vec<u8>) -> Result<(), String> {
            Ok(())
        }
        fn recv(&mut self, _: Duration) -> Result<Option<Incoming>, String> {
            Ok(Some(Incoming::Closed))
        }
        fn close_reason(&self) -> Option<String> {
            self.0.map(String::from)
        }
    }

    #[test]
    fn a_short_token_is_refused() {
        assert!(OwnerToken::parse("short").is_err());
    }

    #[test]
    fn without_a_token_session_create_is_unchanged() {
        let (app, mut brain) = mem_pair();
        let mut app = OwnerProof::new(app, None);
        app.send_text(create()).unwrap();
        assert!(received(&mut brain)["data"].get("owner_proof").is_none());
    }

    #[test]
    fn other_messages_pass_through_unchanged() {
        let (app, mut brain) = mem_pair();
        let mut app = OwnerProof::new(app, Some(token()));
        let other = json!({"type": "input.text", "ts": 0, "data": {"text": "hi"}}).to_string();
        app.send_text(other.clone()).unwrap();
        assert_eq!(
            received(&mut brain),
            serde_json::from_str::<Value>(&other).unwrap()
        );
    }
}

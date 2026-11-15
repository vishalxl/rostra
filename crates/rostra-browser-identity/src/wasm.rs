//! Small JSON ABI: one owned input buffer and one owned output buffer.
//!
//! JavaScript writes only the allocation returned by `identity_input`, invokes
//! `identity_command`, then copies the returned output before the next command.
//! No Rust reference survives an exported call. No root is returned except by
//! the explicit recovery command.

use std::cell::RefCell;

use rostra_core::event::{Event, EventContentUnsized, IrohNodeId};
use rostra_core::id::RostraId;
use serde::Deserialize;
use serde_json::{Value, json};
use zeroize::{Zeroize as _, Zeroizing};

use crate::BrowserIdentity;
use crate::protocol::SigningRequest;

/// Identify the supported module ABI before handling any credential.
#[unsafe(no_mangle)]
pub extern "C" fn identity_version() -> u32 {
    crate::protocol::BROWSER_IDENTITY_VERSION
}

#[derive(Default)]
struct Runtime {
    /// Owned input allocation, wiped after processing.
    input: Vec<u8>,
    /// Owned output allocation, wiped before reuse.
    output: Vec<u8>,
    /// The only persistent root in this module.
    identity: Option<BrowserIdentity>,
    /// Exactly one prepared event may consume the following binary input.
    pending_event: Option<(Event, u64)>,
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::default();
}

#[derive(Deserialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    PrepareEvent {
        event: Event,
        now: u64,
    },
    Import {
        phrase: String,
    },
    Generate {
        entropy: [u8; 32],
    },
    Recover,
    Lock,
    Wrap {
        key: [u8; 32],
        generation: String,
        nonce: [u8; 24],
    },
    Unwrap {
        key: [u8; 32],
        id: RostraId,
        generation: String,
        wrapped: crate::WrappedIdentity,
        endpoint: IrohNodeId,
    },
    Authenticate {
        origin: String,
        nonce: String,
        endpoint: IrohNodeId,
    },
    Sign {
        request: SigningRequest,
        now: u64,
    },
}

impl Runtime {
    fn execute(&mut self, command: Command) -> Result<Value, String> {
        match command {
            Command::Unwrap {
                key,
                id,
                generation,
                wrapped,
                endpoint,
            } => {
                // Failed restoration must not leave an earlier account active.
                self.identity = None;
                let mut identity = BrowserIdentity::unwrap(key, id, &generation, wrapped)?;
                identity.set_endpoint(endpoint);
                self.identity = Some(identity);
                Ok(json!({ "id": id }))
            }
            Command::Import { phrase } => {
                self.identity = Some(BrowserIdentity::import(&Zeroizing::new(phrase))?);
                Ok(json!({ "id": self.identity.as_ref().unwrap().id() }))
            }
            Command::Generate { entropy } => {
                self.identity = Some(BrowserIdentity::from_entropy(entropy));
                Ok(json!({ "id": self.identity.as_ref().unwrap().id() }))
            }
            Command::Lock => {
                self.identity = None;
                self.pending_event = None;
                Ok(json!({}))
            }
            command => {
                let identity = self.identity.as_mut().ok_or("Identity is locked")?;
                match command {
                    Command::PrepareEvent { event, now } => {
                        if event.author != identity.id()
                            || u32::from(event.content_len) as usize
                                > crate::protocol::MAX_EVENT_CONTENT_BYTES
                        {
                            return Err("Unsupported event proposal".into());
                        }
                        self.pending_event = Some((event, now));
                        Ok(json!({}))
                    }
                    Command::Wrap {
                        key,
                        generation,
                        nonce,
                    } => Ok(json!({ "wrapped": identity.wrap(key, generation, nonce)? })),
                    Command::Recover => Ok(json!({ "phrase": identity.recovery_phrase() })),
                    Command::Authenticate {
                        origin,
                        nonce,
                        endpoint,
                    } => {
                        identity.set_endpoint(endpoint);
                        Ok(json!({ "signature": identity.authenticate(&origin, &nonce)? }))
                    }
                    Command::Sign { request, now } => {
                        Ok(json!({ "signature": identity.sign(request, now)? }))
                    }
                    _ => unreachable!(),
                }
            }
        }
    }

    fn output(&mut self, result: Result<Value, String>) -> usize {
        let output = match result {
            Ok(value) => json!({ "ok": value }),
            Err(error) => json!({ "error": error }),
        };
        self.output = serde_json::to_vec(&output).expect("JSON response");
        self.output.len()
    }
}

/// Allocate the input buffer; a zero pointer means the request exceeds the cap.
#[unsafe(no_mangle)]
pub extern "C" fn identity_input(length: usize) -> usize {
    if length > 64 * 1024 {
        return 0;
    }
    RUNTIME.with_borrow_mut(|runtime| {
        runtime.input.zeroize();
        runtime.output.zeroize();
        runtime.input.resize(length, 0);
        runtime.input.as_mut_ptr() as usize
    })
}

/// Allocate only the exact content length of the previously prepared event.
#[unsafe(no_mangle)]
pub extern "C" fn identity_event_input(length: usize) -> usize {
    RUNTIME.with_borrow_mut(|runtime| {
        let Some((event, _)) = runtime.pending_event else {
            return 0;
        };
        if length != u32::from(event.content_len) as usize
            || length > crate::protocol::MAX_EVENT_CONTENT_BYTES
        {
            return 0;
        }
        runtime.input.zeroize();
        runtime.output.zeroize();
        runtime.input.resize(length, 0);
        runtime.input.as_mut_ptr() as usize
    })
}

/// Process the input once, wipe it, and return the output length.
#[unsafe(no_mangle)]
pub extern "C" fn identity_command() -> usize {
    RUNTIME.with_borrow_mut(|runtime| {
        // Binary data cannot be reinterpreted as an arbitrary large command.
        let command = (runtime.input.len() <= 64 * 1024)
            .then(|| serde_json::from_slice::<Command>(&runtime.input).ok())
            .flatten();
        runtime.pending_event = None;
        runtime.input.zeroize();
        let result = command
            .ok_or_else(|| "Invalid identity command".to_owned())
            .and_then(|command| runtime.execute(command));
        runtime.output(result)
    })
}

/// Consume one binary event body without converting it through JSON or hex.
#[unsafe(no_mangle)]
pub extern "C" fn identity_sign_event() -> usize {
    RUNTIME.with_borrow_mut(|runtime| {
        let result = (|| {
            let (event, now) = runtime.pending_event.take().ok_or("No prepared event")?;
            if runtime.input.len() != u32::from(event.content_len) as usize {
                return Err("Event content length mismatch".into());
            }
            let content = EventContentUnsized::from_slice(&runtime.input);
            let identity = runtime.identity.as_mut().ok_or("Identity is locked")?;
            Ok(json!({ "signature": identity.sign_event(event, content, now)? }))
        })();
        runtime.input.zeroize();
        runtime.output(result)
    })
}

/// Return the output allocation, valid until the next input allocation.
#[unsafe(no_mangle)]
pub extern "C" fn identity_output() -> usize {
    RUNTIME.with_borrow(|runtime| runtime.output.as_ptr() as usize)
}

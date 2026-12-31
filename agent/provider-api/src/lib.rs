//! The brxsys AI provider API: how the agent talks to model providers. It's the agent's
//! interface; providers depend on this crate and implement it. A provider is a package
//! (or a dev tunnel) with the label [`LABEL`] set to the API version it speaks, [`VERSION`]. It's
//! called through the system's proxy, at `/pkg/<provider>/` followed by the paths below.
//!
//! Version 1:
//! - `GET` [`MODELS_PATH`] returns a [`ModelList`]: the provider's name and the models it can use
//!   now. An empty list means it can't answer yet (e.g. it isn't signed in).
//! - `POST` [`MESSAGES_PATH`] takes a [`MessagesRequest`] and answers with server-sent events, one
//!   [`Event`] each (see [`sse`]): the reply's `text` and `thinking` as they come, then `usage` and
//!   `stop`, or an `error`. A request that can't be answered at all (unknown model, bad request) is
//!   refused with an HTTP error and `{ "error": "..." }` instead.
//!
//! Tools: the request's `tools` may be called. The answer then has `tool_use` events and stops
//! with `tool_use`; the caller runs the calls and asks again with the reply and a user message of
//! `tool_result` blocks. The types are open where that matters: unknown block, event and stop
//! kinds read as `Unknown`, for callers to skip.
//!
//! Version 1.1 ([`REVISION`]) adds images, compatibly, so the label stays [`VERSION`]:
//! - [`ContentBlock::Image`], in a `tool_result`'s content and in user messages. A provider of
//!   1.0 reads them as `Unknown` and skips them.
//! - [`Model::vision`]: whether the model can see images. Callers send images only to models that
//!   say so, and describe them in text for the others; a model list without it means no vision.
//!
//! Version 1.2 adds typed errors, compatibly:
//! - [`Event::Error`]'s `kind` and `resets_at`: a provider whose account reached its usage limit
//!   says so with [`ErrorKind::UsageLimit`] and, if it knows, when the limit resets. Callers of 1.1
//!   ignore them and see an ordinary error; a provider of 1.1 sends neither.
//!
//! Version 1.3 adds branches, compatibly:
//! - [`MessagesRequest::branch_of`]: the conversation a new one starts from, so a provider can reuse
//!   what the model has read. A provider of 1.2 ignores it and answers the same, only slower.

mod messages;
mod models;
pub mod sse;

pub use messages::*;
pub use models::*;

pub const LABEL: &str = "brxsys.ai-provider";
pub const VERSION: &str = "1";
/// The revision of [`VERSION`] this crate describes: changes in a revision are compatible, so
/// providers and callers of the same version work together whichever revision each speaks.
pub const REVISION: &str = "1.3";
pub const MODELS_PATH: &str = "/ai/v1/models";
pub const MESSAGES_PATH: &str = "/ai/v1/messages";

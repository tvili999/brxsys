//! The brxsys tool API: how packages give the agent tools, skills and UIs. It's the agent's
//! interface; packages depend on this crate and implement it. A tool package is a package (or a
//! dev tunnel) with the label [`LABEL`] set to the API version it speaks, [`VERSION`]. It's called
//! through the system's proxy with the agent's package token, at `/pkg/<package>/` followed by the paths below.
//!
//! Version 1:
//! - `GET` [`TOOLS_PATH`] returns its tools, as [`ToolDefinition`]s.
//! - `POST` [`TOOLS_PATH`]`/<name>` runs one: a [`ToolCall`] in, a [`ToolOutput`] out. A call that
//!   fails answers an HTTP error with `{ "error": "..." }` instead, which the model gets as the
//!   tool's error.
//! - `POST` [`TOOLS_PATH`]`/<name>/`[`CANCEL`], optional: the agent gave up a call of the tool
//!   because the user (or a package) stopped the run that was waiting for it. The body is the
//!   [`ToolCall`] it gave up, with its session and input. A tool that started something that goes
//!   on without the call (a command in a shell) may end it here, for that session only, and
//!   answers 2xx. The run is over by then: nothing waits for the answer, and the agent only logs
//!   what goes wrong. A package without it answers 404, and is left alone. A call cut off any other way (the
//!   agent restarting, the connection breaking) isn't cancelled, so this is the only sign of a
//!   real stop.
//!
//! The model sees a package's tools as `<package>_<name>`, so names are short and plain:
//! lowercase letters, digits and `_`.
//!
//! A tool's output is text, and images ([`Content::Image`], shaped like MCP's `ImageContent`): PNG,
//! JPEG, GIF or WebP ([`IMAGE_TYPES`]). The agent scales big images down, takes a few per call
//! and turns them into text for models that can't see images. An agent that doesn't know images
//! reads them as [`Content::Unknown`] and skips them. A tool that reads files tells an image by
//! its content with [`image_info`].
//!
//! **Skills, version 1.** A package with the label [`SKILLS_LABEL`] set to [`VERSION`] gives the
//! agent skills: written-down ways of doing kinds of tasks, in the Agent Skills format (a
//! `SKILL.md` with `name` and `description` frontmatter, and any files it points to).
//! - `GET` [`SKILLS_PATH`] returns them, as [`SkillSummary`]s.
//! - `GET` [`SKILLS_PATH`]`/<name>/<path>` returns one of a skill's files as text, `SKILL.md` or
//!   one of its `files`.
//!
//! The model sees them as `<package>/<name>`, finds them with its skill search and reads them, but
//! can't change them. Names are like the agent's own skills': lowercase letters, digits and single
//! hyphens, at most 64.
//!
//! **UIs, version 1.** A package with the label [`UI_LABEL`] set to [`VERSION`] has UIs the agent
//! can show in its replies: small pages of the package, in the middle of a sentence or as a block
//! of their own, e.g. a value or a form.
//! - `GET` [`UI_PATH`] returns them, as [`UiDefinition`]s.
//! - `POST` [`UI_PATH`]`/<name>/`[`CHECK`], optional: a [`UiCheck`] with the parameters the model
//!   wants to show the UI with, which fit its schema already. For what a schema can't say, e.g.
//!   that something exists. Any 2xx takes them; an error with `{ "error": "..." }` refuses them,
//!   and its text goes to the model. A package without it answers 404 (or 405), which takes them
//!   too: refuse with another status, e.g. 400. It only checks: the UI may still not be made.
//! - `POST` [`UI_PATH`]`/<name>/`[`PREPARE`], optional: the same [`UiCheck`], once the parameters
//!   were taken and the UI is about to be made. The package can start what the page will need, and
//!   answers right away with a [`UiPrepared`], or with 204 when it has nothing to say. The agent
//!   keeps its `reference` with the UI, and the page gets it with its context. An error refuses
//!   the UI, and a package without it answers 404 (or 405), both as for the check.
//!
//! The model shows one with the agent's tool `ui_create`, which takes it as `<package>/<name>` with
//! its parameters, and gives back a reference, `brx-ui:<id>`, for a Markdown link in the reply.
//! Names are like skills': lowercase letters, digits and single hyphens, at most 64. The model isn't told
//! of the UIs there are: a skill of the package says which it has, and when and how to use them.
//!
//! The page gets its parameters, tells its size and gives its answer with `getUi()` of
//! `@brxsys/client` (see its README), and runs as the user like any page of the package. An answer
//! becomes the user's next message, which the model reads. The parameters and the answer are part
//! of the stored conversation: **never put a secret in either**, only e.g. the name it's kept
//! under. `demo-app` has an example of both kinds.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const LABEL: &str = "brxsys.ai-tools";
pub const VERSION: &str = "1";
pub const TOOLS_PATH: &str = "/ai/v1/tools";
/// The last segment of a tool's cancel path: `TOOLS_PATH/<name>/cancel`.
pub const CANCEL: &str = "cancel";
pub const SKILLS_LABEL: &str = "brxsys.ai-skills";
pub const SKILLS_PATH: &str = "/ai/v1/skills";
pub const SKILL_FILE: &str = "SKILL.md";
pub const UI_LABEL: &str = "brxsys.ai-ui";
pub const UI_PATH: &str = "/ai/v1/ui";
/// The last segment of a UI's check path: `UI_PATH/<name>/check`.
pub const CHECK: &str = "check";
/// The last segment of the path that tells a UI's package it's made: `UI_PATH/<name>/prepare`.
pub const PREPARE: &str = "prepare";
/// The longest a [`UiPrepared::reference`] may be, in bytes.
pub const MAX_REFERENCE_BYTES: usize = 500;
/// The media types of the images a tool may return.
pub const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SkillSummary {
    pub name: String,
    /// What it's for and when to use it, as in its frontmatter: searches match against it.
    pub description: String,
    /// Whether its name and description are in every prompt of the agent, so the model always
    /// knows it. For what applies to most tasks: it costs every run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// Its other files, by path, e.g. `reference/api.md`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct UiDefinition {
    pub name: String,
    /// What it shows and when to use it, for the model.
    pub description: String,
    /// JSON Schema of its parameters, an object.
    pub params: Value,
    /// Its page in the package, e.g. `/ui/value`.
    pub path: String,
    /// The ways it can be shown, at least one. Written the other way in a reply, it's shown the way
    /// it can.
    pub display: Vec<Display>,
    /// Whether the user answers it (a form): the session then waits for them. It takes one answer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub answers: bool,
}

/// How a UI is shown in a reply.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Display {
    /// In the middle of a sentence, about as high as its line.
    Inline,
    /// On its own, as wide as a reply.
    Block,
    /// A way from a newer version of the API.
    #[serde(other)]
    Unknown,
}

/// Parameters for a UI, for its package to check, or to prepare the UI with.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct UiCheck {
    /// As the UI's `params` describes.
    pub params: Value,
    /// The caller's id for the conversation, as in a [`ToolCall`].
    pub session: String,
    /// The system's id of the user the conversation is with, who will see it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<i64>,
    /// Nobody is there to answer: a package started the reply this UI is for, as an automation
    /// does, and not the user. A package refuses a UI that's no use without an answer. Left out when
    /// the user is there, and by an agent that doesn't say.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unattended: bool,
}

/// What a package says when one of its UIs is made.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct UiPrepared {
    /// What the package will know this UI by, at most [`MAX_REFERENCE_BYTES`], e.g. an id. It's
    /// stored with the conversation and anyone who sees that can read it, so it must be no secret,
    /// and knowing it mustn't be enough to see what's behind it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    /// What it does and when to use it, for the model.
    pub description: String,
    /// JSON Schema of its input, an object.
    pub input_schema: Value,
    /// Whether the user has to approve each call before it runs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub requires_approval: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ToolCall {
    /// As the tool's `input_schema` describes; the model wrote it, so it's checked.
    pub input: Value,
    /// The caller's id for the conversation, opaque. A package may keep state per session (e.g.
    /// open shells), next to the calling package (`X-Brxsys-Source-Pkg`).
    pub session: String,
    /// The system's id of the user the conversation is with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ToolOutput {
    pub content: Vec<Content>,
    /// Whether it failed; the content says why.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_error: bool,
}

impl ToolOutput {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![Content::Text { text: text.into() }],
            is_error: false,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            is_error: true,
            ..Self::text(text)
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Content {
    Text {
        text: String,
    },
    /// An image, as MCP has it: `{"type": "image", "mimeType": "image/png", "data": "<base64>"}`.
    /// One of [`IMAGE_TYPES`]. Missing fields read as empty, so that one broken image is
    /// left out with a note rather than failing the whole output.
    Image {
        #[serde(rename = "mimeType", default)]
        mime_type: String,
        /// The image file's bytes, base64-encoded (standard alphabet, with padding).
        #[serde(default)]
        data: String,
    },
    /// A kind from a newer version of the API.
    #[serde(other)]
    Unknown,
}

impl Content {
    /// An image from its file's bytes.
    pub fn image(mime_type: impl Into<String>, data: impl Into<String>) -> Self {
        Self::Image {
            mime_type: mime_type.into(),
            data: data.into(),
        }
    }
}

/// What an image file is, from its first bytes: see [`image_info`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageInfo {
    /// One of [`IMAGE_TYPES`].
    pub mime_type: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Whether a file's bytes are a PNG, JPEG, GIF or WebP image, by its content (not its name), and
/// its type and size in pixels from its header. `None` for anything else, and for an image whose
/// header is cut short or says it's empty. Only the header is read: the image itself may still be
/// broken.
pub fn image_info(bytes: &[u8]) -> Option<ImageInfo> {
    let u16_le = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let u24_le = |at: usize| {
        let b = bytes.get(at..at + 3)?;
        Some(u32::from(b[0]) | (u32::from(b[1]) << 8) | (u32::from(b[2]) << 16))
    };
    let (mime_type, width, height) = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        // The first chunk is IHDR: width and height, big-endian.
        if bytes.get(12..16)? != b"IHDR" {
            return None;
        }
        let size = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        ("image/png", size(16)?, size(20)?)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        ("image/gif", u16_le(6)?.into(), u16_le(8)?.into())
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        let (height, width) = jpeg_size(bytes)?;
        ("image/jpeg", width.into(), height.into())
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12)? == b"WEBP" {
        match bytes.get(12..16)? {
            // Lossy: a key frame's start code, then 14-bit sizes.
            b"VP8 " if bytes.get(23..26)? == b"\x9d\x01\x2a" => (
                "image/webp",
                u32::from(u16_le(26)? & 0x3fff),
                u32::from(u16_le(28)? & 0x3fff),
            ),
            // Lossless: a signature byte, then the sizes less one, 14 bits each.
            b"VP8L" if *bytes.get(20)? == 0x2f => {
                let bits = u32::from_le_bytes(bytes.get(21..25)?.try_into().ok()?);
                ("image/webp", (bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
            }
            // Extended: the canvas's sizes less one, 24 bits each.
            b"VP8X" => ("image/webp", u24_le(24)? + 1, u24_le(27)? + 1),
            _ => return None,
        }
    } else {
        return None;
    };
    (width > 0 && height > 0).then_some(ImageInfo {
        mime_type,
        width,
        height,
    })
}

/// A JPEG's height and width, from its first start-of-frame segment.
fn jpeg_size(bytes: &[u8]) -> Option<(u16, u16)> {
    let mut at = 2;
    loop {
        // Markers may be padded with any number of 0xff.
        if *bytes.get(at)? != 0xff {
            return None;
        }
        while *bytes.get(at)? == 0xff {
            at += 1;
        }
        let marker = *bytes.get(at)?;
        at += 1;
        match marker {
            // Markers without a segment: TEM, RST0-7.
            0x01 | 0xd0..=0xd7 => continue,
            // The image starts again, or ends, before a frame: not a JPEG we can read.
            0xd8 | 0xd9 => return None,
            _ => {}
        }
        let len = usize::from(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
        // Start of frame, except DHT (c4), JPG (c8) and DAC (cc): length, precision, height,
        // width.
        if matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let size = |at: usize| Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
            return Some((size(at + 3)?, size(at + 5)?));
        }
        if len < 2 {
            return None;
        }
        at += len;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn tells_images_by_their_content() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\x03\x20\0\0\x02\x58\x08\x06\0\0\0";
        let info = |mime_type, width, height| {
            Some(ImageInfo {
                mime_type,
                width,
                height,
            })
        };
        assert_eq!(image_info(png), info("image/png", 800, 600));
        assert_eq!(image_info(b"GIF89a\x10\0\x20\0\xf7\0\0"), info("image/gif", 16, 32));
        // An APP0 segment, then a baseline frame (c0) of 480x640.
        let jpeg = b"\xff\xd8\xff\xe0\0\x10JFIF\0\x01\x01\0\0\x01\0\x01\0\0\
                     \xff\xff\xc0\0\x11\x08\x02\x80\x01\xe0\x03\x01\x22\0";
        assert_eq!(image_info(jpeg), info("image/jpeg", 480, 640));
        let lossy = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\x30\x01\0\x9d\x01\x2a\x40\x01\xf0\0";
        assert_eq!(image_info(lossy), info("image/webp", 320, 240));
        // 100x50: 99 | 49 << 14.
        let bits = (99u32 | (49 << 14)).to_le_bytes();
        let mut lossless = b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f".to_vec();
        lossless.extend(bits);
        assert_eq!(image_info(&lossless), info("image/webp", 100, 50));
        let extended = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x10\0\0\0\xff\x0f\0\x37\x08\0";
        assert_eq!(image_info(extended), info("image/webp", 4096, 2104));

        // Not images, whatever their names would say; cut short; empty.
        for bytes in [
            &b""[..],
            b"hello, world",
            b"%PDF-1.7",
            b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0",
            b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\0\0\0\0\x10",
            b"GIF89a\x10",
            b"\xff\xd8\xff\xe0\0\x10JFIF",
            b"\xff\xd8\xff\xd9",
            b"RIFF\0\0\0\0WAVEfmt ",
            b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\x30\x01\0\0\0\0\x40\x01\xf0\0",
        ] {
            assert_eq!(image_info(bytes), None, "{bytes:?}");
        }
    }

    #[test]
    fn reads_and_writes_the_wire_format() {
        let tool: ToolDefinition = serde_json::from_value(json!({
            "name": "shell", "description": "d", "input_schema": {"type": "object"},
        }))
        .unwrap();
        assert!(!tool.requires_approval);
        assert_eq!(
            serde_json::to_value(ToolOutput::error("no")).unwrap(),
            json!({"content": [{"type": "text", "text": "no"}], "is_error": true})
        );
        let output: ToolOutput =
            serde_json::from_value(json!({"content": [{"type": "audio"}]})).unwrap();
        assert_eq!(output.content, [Content::Unknown]);
    }

    #[test]
    fn reads_and_writes_uis() {
        let wire = json!({
            "name": "form", "description": "d", "params": {"type": "object"},
            "path": "/ui/form", "display": ["inline", "block"], "answers": true,
        });
        let ui: UiDefinition = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(ui.display, [Display::Inline, Display::Block]);
        assert_eq!(serde_json::to_value(&ui).unwrap(), wire);
        // It needn't say it takes no answer, and a newer way to show it still reads.
        let ui: UiDefinition = serde_json::from_value(json!({
            "name": "value", "description": "d", "params": {}, "path": "/", "display": ["popup"],
        }))
        .unwrap();
        assert_eq!((ui.display, ui.answers), (vec![Display::Unknown], false));

        // An agent that doesn't say so has the user there, and one that has them there needn't say it.
        let wire = json!({ "params": {}, "session": "1", "user": 1 });
        let mut check: UiCheck = serde_json::from_value(wire.clone()).unwrap();
        assert!(!check.unattended);
        assert_eq!(serde_json::to_value(&check).unwrap(), wire);
        check.unattended = true;
        assert_eq!(serde_json::to_value(&check).unwrap()["unattended"], true);
    }

    #[test]
    fn reads_and_writes_images_as_mcp_does() {
        let wire = json!({"content": [
            {"type": "text", "text": "a screenshot"},
            {"type": "image", "mimeType": "image/png", "data": "iVBORw0KGgo="},
        ]});
        let output: ToolOutput = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(
            output.content[1],
            Content::image("image/png", "iVBORw0KGgo=")
        );
        assert_eq!(serde_json::to_value(&output).unwrap(), wire);
        // A broken one still reads, for the agent to leave out with a note.
        let broken: ToolOutput = serde_json::from_value(
            json!({"content": [{"type": "image", "mimeType": "image/png"}]}),
        )
        .unwrap();
        assert_eq!(broken.content, [Content::image("image/png", "")]);
    }
}

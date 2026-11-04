//! Host-side projections of the WIT surface records of the
//! `itala:plugin@0.2.0` package.
//!
//! These plain Rust types mirror the records in `wit/plugin.wit`
//! one-to-one so the host tree never depends on guest-side bindgen
//! output; `ext-runtime`
//! converts between these projections and the engine's generated
//! payload records. Serialized field names follow the contract's
//! kebab-case, and the exact shapes are pinned by JSON goldens in
//! `tests/surface_types.rs` — they cross the engine boundary and are
//! stable within the 0.2.x line.

use serde::{Deserialize, Serialize};
use smol_str::SmolStr;

/// Static identity of a tool plugin, mirroring the `tool-meta` record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolMeta {
    /// Stable plugin identifier (e.g. `"com.example.word-count"`).
    pub id: SmolStr,
    /// Human-readable name, shown in listings and help.
    pub name: SmolStr,
    /// One-line description of what the tool does.
    pub description: SmolStr,
}

/// Input to one tool run, mirroring the `tool-input` record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ToolInput {
    /// The text to transform.
    pub text: String,
    /// Vault path of the note the text came from, when invoked from one.
    pub note_path: Option<String>,
}

/// Output of one tool run, mirroring the `tool-output` record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolOutput {
    /// The transformed text.
    pub text: String,
}

/// Static identity of an exporter plugin, mirroring `exporter-meta`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExporterMeta {
    /// Stable plugin identifier (e.g. `"com.example.html"`).
    pub id: SmolStr,
    /// Human-readable name of the output format.
    pub name: SmolStr,
    /// One-line description of what the exporter produces.
    pub description: SmolStr,
}

/// One caller-supplied exporter option, mirroring `export-option`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportOption {
    /// Option name.
    pub key: String,
    /// Option value.
    pub value: String,
}

/// Input to one export run, mirroring `export-input`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportInput {
    /// The note's markdown source.
    pub note: String,
    /// Caller-supplied options.
    pub options: Vec<ExportOption>,
}

/// Output of one export run, mirroring `export-output`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct ExportOutput {
    /// The rendered bytes.
    pub data: Vec<u8>,
    /// Media type of `data` (e.g. `"text/html"`).
    pub media_type: String,
    /// Filename extension for `data` (e.g. `"html"`).
    pub extension: String,
}

/// Declared shape of a command plugin, mirroring `command-spec`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandSpec {
    /// Stable plugin identifier (e.g. `"com.example.summary"`).
    pub id: SmolStr,
    /// The command name the CLI routes on (e.g. `"summary"`).
    pub name: SmolStr,
    /// One-line description, shown in help.
    pub description: SmolStr,
}

/// Input to one command run, mirroring `command-input`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandInput {
    /// Command-line arguments, verbatim.
    pub args: Vec<String>,
}

/// Output of one command run, mirroring `command-output`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct CommandOutput {
    /// The command's output text (stdout).
    pub text: String,
    /// Process-style exit code; 0 means success.
    pub exit_code: u32,
}

/// The fence info tag a renderer claims, mirroring `renderer-claim`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct RendererClaim {
    /// The code-fence info tag this renderer handles (e.g. `"mermaid"`).
    pub info_tag: String,
}

/// Input to one render run, mirroring `render-input`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderInput {
    /// The verbatim block text (fence body, markers excluded).
    pub block: String,
}

/// Accessibility metadata for a rendered block, mirroring `a11y`.
///
/// Required on every [`RenderedBlock`]; a block without it is
/// `ext-render`'s typed rejection, never a default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct A11y {
    /// Accessibility role of the replacement (e.g. `"img"`).
    pub role: String,
    /// Accessible label describing the rendered content.
    pub label: String,
}

/// A rendered replacement for one block, mirroring `rendered-block`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RenderedBlock {
    /// The rendered replacement text.
    pub text: String,
    /// Accessibility metadata; required, never defaulted.
    pub a11y: A11y,
}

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

use itala_kernel::wasm;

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

// ---------------------------------------------------------------------------
// Cross-boundary conversions.
//
// The engine-boundary payload records are kernel-owned
// (`itala_kernel::wasm`, so the adapter → kernel arrow holds). These
// conversions are the only bridge: projection → payload via `to_wasm()`
// (guest-bound calls), payload → projection via `From` (guest results).
// They are lossless by construction — `String` ↔ `SmolStr` never drops
// data — and pinned by round-trip fixtures in `tests/surface_convert.rs`.
// ---------------------------------------------------------------------------

impl ToolMeta {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::ToolMeta {
        wasm::ToolMeta {
            id: self.id.to_string(),
            name: self.name.to_string(),
            description: self.description.to_string(),
        }
    }
}

impl From<wasm::ToolMeta> for ToolMeta {
    fn from(value: wasm::ToolMeta) -> Self {
        Self {
            id: value.id.into(),
            name: value.name.into(),
            description: value.description.into(),
        }
    }
}

impl ToolInput {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::ToolInput {
        wasm::ToolInput {
            text: self.text.clone(),
            note_path: self.note_path.clone(),
        }
    }
}

impl From<wasm::ToolInput> for ToolInput {
    fn from(value: wasm::ToolInput) -> Self {
        Self {
            text: value.text,
            note_path: value.note_path,
        }
    }
}

impl ToolOutput {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::ToolOutput {
        wasm::ToolOutput {
            text: self.text.clone(),
        }
    }
}

impl From<wasm::ToolOutput> for ToolOutput {
    fn from(value: wasm::ToolOutput) -> Self {
        Self { text: value.text }
    }
}

impl ExporterMeta {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::ExporterMeta {
        wasm::ExporterMeta {
            id: self.id.to_string(),
            name: self.name.to_string(),
            description: self.description.to_string(),
        }
    }
}

impl From<wasm::ExporterMeta> for ExporterMeta {
    fn from(value: wasm::ExporterMeta) -> Self {
        Self {
            id: value.id.into(),
            name: value.name.into(),
            description: value.description.into(),
        }
    }
}

impl ExportOption {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::ExportOption {
        wasm::ExportOption {
            key: self.key.clone(),
            value: self.value.clone(),
        }
    }
}

impl From<wasm::ExportOption> for ExportOption {
    fn from(value: wasm::ExportOption) -> Self {
        Self {
            key: value.key,
            value: value.value,
        }
    }
}

impl ExportInput {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::ExportInput {
        wasm::ExportInput {
            note: self.note.clone(),
            options: self.options.iter().map(ExportOption::to_wasm).collect(),
        }
    }
}

impl From<wasm::ExportInput> for ExportInput {
    fn from(value: wasm::ExportInput) -> Self {
        Self {
            note: value.note,
            options: value.options.into_iter().map(ExportOption::from).collect(),
        }
    }
}

impl ExportOutput {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::ExportOutput {
        wasm::ExportOutput {
            data: self.data.clone(),
            media_type: self.media_type.clone(),
            extension: self.extension.clone(),
        }
    }
}

impl From<wasm::ExportOutput> for ExportOutput {
    fn from(value: wasm::ExportOutput) -> Self {
        Self {
            data: value.data,
            media_type: value.media_type,
            extension: value.extension,
        }
    }
}

impl CommandSpec {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::CommandSpec {
        wasm::CommandSpec {
            id: self.id.to_string(),
            name: self.name.to_string(),
            description: self.description.to_string(),
        }
    }
}

impl From<wasm::CommandSpec> for CommandSpec {
    fn from(value: wasm::CommandSpec) -> Self {
        Self {
            id: value.id.into(),
            name: value.name.into(),
            description: value.description.into(),
        }
    }
}

impl CommandInput {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::CommandInput {
        wasm::CommandInput {
            args: self.args.clone(),
        }
    }
}

impl From<wasm::CommandInput> for CommandInput {
    fn from(value: wasm::CommandInput) -> Self {
        Self { args: value.args }
    }
}

impl CommandOutput {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::CommandOutput {
        wasm::CommandOutput {
            text: self.text.clone(),
            exit_code: self.exit_code,
        }
    }
}

impl From<wasm::CommandOutput> for CommandOutput {
    fn from(value: wasm::CommandOutput) -> Self {
        Self {
            text: value.text,
            exit_code: value.exit_code,
        }
    }
}

impl RendererClaim {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::RendererClaim {
        wasm::RendererClaim {
            info_tag: self.info_tag.clone(),
        }
    }
}

impl From<wasm::RendererClaim> for RendererClaim {
    fn from(value: wasm::RendererClaim) -> Self {
        Self {
            info_tag: value.info_tag,
        }
    }
}

impl RenderInput {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::RenderInput {
        wasm::RenderInput {
            block: self.block.clone(),
        }
    }
}

impl From<wasm::RenderInput> for RenderInput {
    fn from(value: wasm::RenderInput) -> Self {
        Self { block: value.block }
    }
}

impl A11y {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::A11y {
        wasm::A11y {
            role: self.role.clone(),
            label: self.label.clone(),
        }
    }
}

impl From<wasm::A11y> for A11y {
    fn from(value: wasm::A11y) -> Self {
        Self {
            role: value.role,
            label: value.label,
        }
    }
}

impl RenderedBlock {
    /// Converts to the engine-boundary payload record.
    #[must_use]
    pub fn to_wasm(&self) -> wasm::RenderedBlock {
        wasm::RenderedBlock {
            text: self.text.clone(),
            a11y: self.a11y.to_wasm(),
        }
    }
}

impl From<wasm::RenderedBlock> for RenderedBlock {
    fn from(value: wasm::RenderedBlock) -> Self {
        Self {
            text: value.text,
            a11y: A11y::from(value.a11y),
        }
    }
}

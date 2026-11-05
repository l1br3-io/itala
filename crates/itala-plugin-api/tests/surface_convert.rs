//! Conversion fixtures between the host-side projections and the kernel's
//! engine-boundary payload records (`itala_kernel::wasm`).
//!
//! The payload records are kernel-owned so the adapter → kernel dependency
//! arrow holds; these fixtures pin that every record converts losslessly in
//! both directions — the projections are the host tree's only view of the
//! contract, so a field lost here is a field lost across the engine boundary.

use itala_kernel::wasm as wasm_payload;
use itala_plugin_api::{
    A11y, CommandInput, CommandOutput, CommandSpec, ExportInput, ExportOption, ExportOutput,
    ExporterMeta, RenderInput, RenderedBlock, RendererClaim, ToolInput, ToolMeta, ToolOutput,
};

#[test]
fn tool_records_convert_losslessly_both_ways() {
    let meta = ToolMeta {
        id: "itala.fixture.hello".into(),
        name: "Hello".into(),
        description: "echoes stats".into(),
    };
    let round: ToolMeta = meta.to_wasm().into();
    assert_eq!(round, meta);

    let input = ToolInput {
        text: "hello itala".into(),
        note_path: Some("notes/demo.md".into()),
    };
    let round: ToolInput = input.to_wasm().into();
    assert_eq!(round, input);

    let output = ToolOutput {
        text: "2 words".into(),
    };
    let round: ToolOutput = output.to_wasm().into();
    assert_eq!(round, output);
}

#[test]
fn tool_note_path_none_survives_the_boundary() {
    let input = ToolInput {
        text: "loose".into(),
        note_path: None,
    };
    let round: ToolInput = input.to_wasm().into();
    assert_eq!(round.note_path, None);
}

#[test]
fn exporter_records_convert_losslessly_both_ways() {
    let meta = ExporterMeta {
        id: "com.example.html".into(),
        name: "HTML".into(),
        description: "Exports a note as HTML.".into(),
    };
    let round: ExporterMeta = meta.to_wasm().into();
    assert_eq!(round, meta);

    let option = ExportOption {
        key: "theme".into(),
        value: "dark".into(),
    };
    let round: ExportOption = option.to_wasm().into();
    assert_eq!(round, option);

    let input = ExportInput {
        note: "# Title".into(),
        options: vec![option],
    };
    let round: ExportInput = input.to_wasm().into();
    assert_eq!(round, input);

    let output = ExportOutput {
        data: vec![1, 2, 3],
        media_type: "text/html".into(),
        extension: "html".into(),
    };
    let round: ExportOutput = output.to_wasm().into();
    assert_eq!(round, output);
}

#[test]
fn command_records_convert_losslessly_both_ways() {
    let spec = CommandSpec {
        id: "com.example.summary".into(),
        name: "summary".into(),
        description: "Summarizes the vault.".into(),
    };
    let round: CommandSpec = spec.to_wasm().into();
    assert_eq!(round, spec);

    let input = CommandInput {
        args: vec!["--all".into(), "notes/".into()],
    };
    let round: CommandInput = input.to_wasm().into();
    assert_eq!(round, input);

    let output = CommandOutput {
        text: "done".into(),
        exit_code: 3,
    };
    let round: CommandOutput = output.to_wasm().into();
    assert_eq!(round, output);
}

#[test]
fn renderer_records_convert_losslessly_both_ways() {
    let claim = RendererClaim {
        info_tag: "mermaid".into(),
    };
    let round: RendererClaim = claim.to_wasm().into();
    assert_eq!(round, claim);

    let input = RenderInput {
        block: "graph TD; A-->B".into(),
    };
    let round: RenderInput = input.to_wasm().into();
    assert_eq!(round, input);

    let a11y = A11y {
        role: "img".into(),
        label: "diagram: A to B".into(),
    };
    let round: A11y = a11y.to_wasm().into();
    assert_eq!(round, a11y);

    let rendered = RenderedBlock {
        text: "<svg/>".into(),
        a11y,
    };
    let round: RenderedBlock = rendered.to_wasm().into();
    assert_eq!(round, rendered);
}

#[test]
fn payload_records_match_projections_field_for_field() {
    // Structural mirror check: the kernel record type and the projection
    // describe the same WIT record, so converting a projection and reading
    // every field back must preserve each value (field-for-field, not just
    // round-trip equality via derived Eq).
    let payload = wasm_payload::ToolInput {
        text: "field by field".into(),
        note_path: Some("n.md".into()),
    };
    let projection = ToolInput::from(payload);
    assert_eq!(projection.text, "field by field");
    assert_eq!(projection.note_path.as_deref(), Some("n.md"));
}

//! JSON goldens for the host-side surface projections.
//!
//! These types cross the engine boundary as payload records; the exact
//! serialized shapes pinned here are what `ext-runtime` converts to and
//! from bindgen types. Field names serialize in the WIT contract's
//! kebab-case (`note-path`, `media-type`, `exit-code`, `info-tag`).

use itala_plugin_api::{
    A11y, CommandInput, CommandOutput, CommandSpec, ExportInput, ExportOption, ExportOutput,
    ExporterMeta, RenderInput, RenderedBlock, RendererClaim, ToolInput, ToolMeta, ToolOutput,
};
use serde_json::{from_value, json, to_value};

#[test]
fn tool_surface_shapes_are_pinned() {
    let meta = ToolMeta {
        id: "com.example.word-count".into(),
        name: "Word Count".into(),
        description: "Counts words.".into(),
    };
    assert_eq!(
        to_value(&meta).unwrap(),
        json!({
            "id": "com.example.word-count",
            "name": "Word Count",
            "description": "Counts words.",
        })
    );

    let input = ToolInput {
        text: "hello itala".into(),
        note_path: Some("notes/demo.md".into()),
    };
    assert_eq!(
        to_value(&input).unwrap(),
        json!({"text": "hello itala", "note-path": "notes/demo.md"})
    );
    assert_eq!(
        from_value::<ToolInput>(to_value(&input).unwrap()).unwrap(),
        input
    );
}

#[test]
fn tool_note_path_none_serializes_as_explicit_null() {
    let input = ToolInput {
        text: "loose text".into(),
        note_path: None,
    };
    assert_eq!(
        to_value(&input).unwrap(),
        json!({"text": "loose text", "note-path": null})
    );
}

#[test]
fn tool_output_round_trips() {
    let output = ToolOutput {
        text: "2 words".into(),
    };
    assert_eq!(to_value(&output).unwrap(), json!({"text": "2 words"}));
    assert_eq!(
        from_value::<ToolOutput>(to_value(&output).unwrap()).unwrap(),
        output
    );
}

#[test]
fn exporter_surface_shapes_are_pinned() {
    let meta = ExporterMeta {
        id: "com.example.html".into(),
        name: "HTML".into(),
        description: "Exports a note as HTML.".into(),
    };
    assert_eq!(
        to_value(&meta).unwrap(),
        json!({
            "id": "com.example.html",
            "name": "HTML",
            "description": "Exports a note as HTML.",
        })
    );

    let input = ExportInput {
        note: "# Title".into(),
        options: vec![ExportOption {
            key: "theme".into(),
            value: "dark".into(),
        }],
    };
    assert_eq!(
        to_value(&input).unwrap(),
        json!({
            "note": "# Title",
            "options": [{"key": "theme", "value": "dark"}],
        })
    );
    assert_eq!(
        from_value::<ExportInput>(to_value(&input).unwrap()).unwrap(),
        input
    );

    let output = ExportOutput {
        data: vec![b'<', b'h', b'1', b'>'],
        media_type: "text/html".into(),
        extension: "html".into(),
    };
    assert_eq!(
        to_value(&output).unwrap(),
        json!({"data": [60, 104, 49, 62], "media-type": "text/html", "extension": "html"})
    );
    assert_eq!(
        from_value::<ExportOutput>(to_value(&output).unwrap()).unwrap(),
        output
    );
}

#[test]
fn command_surface_shapes_are_pinned() {
    let spec = CommandSpec {
        id: "com.example.summary".into(),
        name: "summary".into(),
        description: "Summarizes the vault.".into(),
    };
    assert_eq!(
        to_value(&spec).unwrap(),
        json!({
            "id": "com.example.summary",
            "name": "summary",
            "description": "Summarizes the vault.",
        })
    );

    let input = CommandInput {
        args: vec!["--all".into()],
    };
    assert_eq!(to_value(&input).unwrap(), json!({"args": ["--all"]}));
    assert_eq!(
        from_value::<CommandInput>(to_value(&input).unwrap()).unwrap(),
        input
    );

    let output = CommandOutput {
        text: "done".into(),
        exit_code: 0,
    };
    assert_eq!(
        to_value(&output).unwrap(),
        json!({"text": "done", "exit-code": 0})
    );
    assert_eq!(
        from_value::<CommandOutput>(to_value(&output).unwrap()).unwrap(),
        output
    );
}

#[test]
fn renderer_surface_shapes_are_pinned() {
    let claim = RendererClaim {
        info_tag: "mermaid".into(),
    };
    assert_eq!(to_value(&claim).unwrap(), json!({"info-tag": "mermaid"}));

    let input = RenderInput {
        block: "graph TD; A-->B".into(),
    };
    assert_eq!(
        to_value(&input).unwrap(),
        json!({"block": "graph TD; A-->B"})
    );
    assert_eq!(
        from_value::<RenderInput>(to_value(&input).unwrap()).unwrap(),
        input
    );

    let rendered = RenderedBlock {
        text: "<svg/>".into(),
        a11y: A11y {
            role: "img".into(),
            label: "diagram: A to B".into(),
        },
    };
    assert_eq!(
        to_value(&rendered).unwrap(),
        json!({"text": "<svg/>", "a11y": {"role": "img", "label": "diagram: A to B"}})
    );
    assert_eq!(
        from_value::<RenderedBlock>(to_value(&rendered).unwrap()).unwrap(),
        rendered
    );
}

#[test]
fn rendered_block_without_a11y_fails_to_deserialize() {
    // a11y is required on the contract; rejecting it here is what lets
    // ext-render treat missing a11y as a typed rejection, not a default.
    let bad = json!({"text": "<svg/>"});
    assert!(from_value::<RenderedBlock>(bad).is_err());
}

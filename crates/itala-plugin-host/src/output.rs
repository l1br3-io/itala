//! Sanitizing of untrusted plugin text for terminal-facing surfaces.
//!
//! Plugin-authored strings (tool output, guest error text) are **untrusted
//! data**: a hostile or buggy guest must not be able to inject ANSI/OSC
//! escape sequences, carriage returns, or other control bytes into the
//! user's terminal. Every M5 surface renders guest text through
//! [`sanitize_guest_text`] — the M4 search lesson (control bytes flattened)
//! applied as one shared helper, not per-surface copies.

/// Flattens guest-authored text for one-result-per-line output.
///
/// Every control byte except the structural `\n` (result-line delimiter)
/// and `\t` is dropped, so escape sequences die on their `ESC`, `CR`
/// never rewrites the line, and NUL never reaches the terminal.
///
/// Unlike the search CLI's single-line fields — which also fold newlines
/// to spaces — line structure is *preserved*: the host prints each guest
/// line as one result line, so only the bytes *within* a line are
/// flattened. A newline a guest embeds in echoed data becomes an extra
/// result line; it cannot carry control bytes, so the injection the rule
/// exists for is still closed.
///
/// ```
/// use itala_plugin_host::sanitize_guest_text;
///
/// // ANSI red starts with ESC, a control byte; the params survive as text.
/// assert_eq!(sanitize_guest_text("evil\x1b[31m.md"), "evil[31m.md");
/// // Tabs and line structure pass through; CR is dropped.
/// assert_eq!(sanitize_guest_text("a\tb\r\nc"), "a\tb\nc");
/// ```
#[must_use]
pub fn sanitize_guest_text(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            line.chars()
                .filter(|c| *c == '\t' || !c.is_control())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::sanitize_guest_text;

    #[test]
    fn drops_ansi_escapes_and_stray_control_bytes() {
        assert_eq!(
            sanitize_guest_text("\x1b]0;title\x07\x00visible\x1b[1;31m"),
            "]0;titlevisible[1;31m"
        );
    }

    #[test]
    fn preserves_tabs_and_line_structure() {
        assert_eq!(
            sanitize_guest_text("one\ntwo\tthree\n\nfour"),
            "one\ntwo\tthree\n\nfour"
        );
    }

    #[test]
    fn empty_and_clean_text_pass_through_unchanged() {
        assert_eq!(sanitize_guest_text(""), "");
        assert_eq!(sanitize_guest_text("plain words"), "plain words");
    }
}

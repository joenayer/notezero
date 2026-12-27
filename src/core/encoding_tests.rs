use super::*;

#[test]
fn issue_205_core_lossy_ansi_save_guard() {
    assert_eq!(count_lossy_ansi_chars(""), 0);
    assert_eq!(count_lossy_ansi_chars("café €100\r\n"), 0);
    assert_eq!(
        count_lossy_ansi_chars("\u{0081}\u{008D}\u{008F}\u{0090}\u{009D}"),
        5
    );
    let sample = "café €\n日本語 🚀";
    assert_eq!(count_lossy_ansi_chars(sample), 4);
    assert!(format_lossy_save_warning(Encoding::Ansi, 1).contains("1 Unicode character "));
    assert!(format_lossy_save_warning(Encoding::Ansi, 4).contains("4 Unicode characters"));
    for enc in [
        Encoding::Utf8,
        Encoding::Utf8Bom,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
    ] {
        assert!(!encode_bytes(sample, enc, LineEnding::Lf).1);
    }
    assert_eq!(
        resolve_lossy_save(
            sample,
            Encoding::Ansi,
            LineEnding::Lf,
            LossySaveChoice::Cancel,
            None,
        ),
        None
    );
    for (eol, sep) in [
        (LineEnding::Lf, "\n"),
        (LineEnding::Crlf, "\r\n"),
        (LineEnding::Cr, "\r"),
    ] {
        assert_eq!(
            resolve_lossy_save(
                sample,
                Encoding::Ansi,
                eol,
                LossySaveChoice::SaveAsUtf8,
                None,
            ),
            Some(LossySavePlan {
                bytes: format!("café €{sep}日本語 🚀").into_bytes(),
                encoding: Encoding::Utf8,
                upgraded_to_utf8: true,
            })
        );
    }
    let pre = encode_bytes(sample, Encoding::Ansi, LineEnding::Lf).0;
    assert_eq!(
        resolve_lossy_save(
            sample,
            Encoding::Ansi,
            LineEnding::Lf,
            LossySaveChoice::SaveLossy,
            Some(pre.clone()),
        ),
        Some(LossySavePlan {
            bytes: pre,
            encoding: Encoding::Ansi,
            upgraded_to_utf8: false,
        })
    );
}

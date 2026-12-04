//! Registry files written by hand in the shape Wine saves them. Every key
//! and value is made up.

use super::*;
use crate::testing::tempdir;

/// A user.reg as Wine writes it: header, then keys separated by blank lines.
const USER_REG: &str = "WINE REGISTRY Version 2
;; All keys relative to REGISTRY\\\\User\\\\S-1-5-21-0-0-0-1000

#arch=win64

[Console] 1794223706
#time=1dc5e2f0a1b2c3d
\"ScreenSize\"=dword:0019004b

[Environment] 1794223111
#time=1dc5e2f0a1b2c3e
\"PATH\"=str(2):\"C:\\\\windows\"
\"Data\"=hex:01,02,\\
  03,04
\"TEMP\"=\"C:\\\\temp\"

[Software\\\\Sample\\\\Key] 1794223000
\"Value\"=\"x\"
";

fn file() -> RegFile {
    RegFile::parse(USER_REG.as_bytes())
}

fn text(lines: &[Vec<u8>]) -> Vec<String> {
    lines
        .iter()
        .map(|line| String::from_utf8(line.clone()).unwrap())
        .collect()
}

#[test]
fn a_file_reads_back_byte_for_byte() {
    assert_eq!(file().bytes(), USER_REG.as_bytes());
    let unterminated = "WINE REGISTRY Version 2\n\n[A] 0\n\"x\"=\"1\"";
    assert_eq!(
        RegFile::parse(unterminated.as_bytes()).bytes(),
        unterminated.as_bytes()
    );
}

#[test]
fn a_key_is_found_by_its_path_in_any_case_and_ends_at_a_blank_line() {
    let file = file();
    let key = file.key("environment").unwrap();
    assert_eq!(
        text(file.key_lines(&key)),
        [
            "#time=1dc5e2f0a1b2c3e",
            "\"PATH\"=str(2):\"C:\\\\windows\"",
            "\"Data\"=hex:01,02,\\",
            "  03,04",
            "\"TEMP\"=\"C:\\\\temp\"",
        ]
    );
    let nested = file.key(r"SOFTWARE\sample\KEY").unwrap();
    assert_eq!(text(file.key_lines(&nested)), ["\"Value\"=\"x\""]);
    assert_eq!(file.key("Sample"), None);
    assert_eq!(file.key(r"Software\Sample"), None);
    assert_eq!(file.key("Console\\"), None);
}

#[test]
fn a_key_ends_at_the_next_key_or_the_end_of_the_file() {
    let file = RegFile::parse(b"[A] 0\n\"a\"=\"1\"\n[B] 0\n\"b\"=\"2\"");
    let first = file.key("A").unwrap();
    assert_eq!(text(file.key_lines(&first)), ["\"a\"=\"1\""]);
    let last = file.key("B").unwrap();
    assert_eq!(text(file.key_lines(&last)), ["\"b\"=\"2\""]);
    assert_eq!(file.value(&last, "absent"), None);
    assert!(file.value(&last, "b").is_some());
}

#[test]
fn every_key_of_a_name_is_found() {
    let file = RegFile::parse(b"[A] 0\n\"a\"=\"1\"\n\n[a] 1\n\"a\"=\"2\"\n");
    assert_eq!(file.keys("A").len(), 2);
}

#[test]
fn a_line_that_is_not_a_whole_key_name_is_not_a_key() {
    let file = RegFile::parse(b"[Unclosed 0\n[Esc\\]aped\\[1\\]] 0\n\"x\"=\"1\"\n");
    assert_eq!(file.key("Unclosed"), None);
    assert_eq!(file.key("Esc"), None);
    assert_eq!(file.key("Esc\\"), None);
    let key = file.key("Esc]aped[1]").unwrap();
    assert_eq!(text(file.key_lines(&key)), ["\"x\"=\"1\""]);
}

#[test]
fn names_are_escaped_as_wine_writes_them() {
    let mut file = RegFile::parse(b"[A] 0\n\"Say \\\"hi\\\"\"=\"1\"\n\"C:\\\\x\"=\"2\"\n");
    let key = file.key("A").unwrap();
    assert!(file.value(&key, "Say \"hi\"").is_some());
    assert!(file.value(&key, r"C:\x").is_some());
    assert_eq!(file.value(&key, "Say "), None);
    file.append_key(r"B[1]\C", &[]);
    let text = String::from_utf8(file.bytes()).unwrap();
    assert!(text.contains("[B\\[1\\]\\\\C] 0"), "{text}");
    assert!(file.key(r"b[1]\c").is_some());
    assert_eq!(hex_lines("q\"", &[1]), ["\"q\\\"\"=hex:01"]);
}

#[test]
fn a_value_is_found_by_name_in_any_case_with_its_continuation_lines() {
    let file = file();
    let key = file.key("Environment").unwrap();
    let data = file.value(&key, "data").unwrap();
    assert_eq!(
        text(file.lines(data.clone())),
        ["\"Data\"=hex:01,02,\\", "  03,04"]
    );
    assert_eq!(file.hex_value(data), Some(vec![1, 2, 3, 4]));
    let temp = file.value(&key, "TEMP").unwrap();
    assert_eq!(text(file.lines(temp)), ["\"TEMP\"=\"C:\\\\temp\""]);
    assert_eq!(file.value(&key, "TEM"), None);
    assert_eq!(file.value(&key, "time"), None);
    assert_eq!(file.value(&key, "ScreenSize"), None);
}

#[test]
fn a_continuation_line_is_never_read_as_a_value() {
    let file = RegFile::parse(b"[A] 0\n\"Blob\"=hex:01,\\\n\"Fake\"=hex:02\n\"Real\"=\"1\"\n");
    let key = file.key("A").unwrap();
    assert_eq!(file.value(&key, "Fake"), None);
    assert_eq!(file.hex_value(file.value(&key, "Blob").unwrap()), None);
    assert!(file.value(&key, "Real").is_some());
    let last = RegFile::parse(b"[A] 0\n\"Blob\"=hex:01,\\");
    let key = last.key("A").unwrap();
    assert_eq!(
        text(last.lines(last.value(&key, "Blob").unwrap())),
        ["\"Blob\"=hex:01,\\"]
    );
}

#[test]
fn hex_data_is_read_only_when_every_pair_is_hex() {
    let read = |line: &str| {
        let file = RegFile::parse(format!("[A] 0\n{line}\n").as_bytes());
        let key = file.key("A").unwrap();
        file.hex_value(file.value(&key, "v").unwrap())
    };
    assert_eq!(read("\"v\"=hex:"), Some(vec![]));
    assert_eq!(read("\"v\"=hex:ff,00,Ab"), Some(vec![0xff, 0x00, 0xab]));
    assert_eq!(read("\"v\"=hex: 0a , 0b"), Some(vec![0x0a, 0x0b]));
    for odd in [
        "\"v\"=\"text\"",
        "\"v\"=hex(2):41,00",
        "\"v\"=hex:1",
        "\"v\"=hex:123",
        "\"v\"=hex:zz",
        "\"v\"=hex:01,,02",
        "\"v\"=hex:01,",
    ] {
        assert_eq!(read(odd), None, "{odd}");
    }
}

#[test]
fn a_line_is_added_as_the_last_of_its_key() {
    let mut file = file();
    let key = file.key("Environment").unwrap();
    file.add_line(&key, b"\"NEW\"=\"1\"".to_vec());
    let key = file.key("Environment").unwrap();
    assert_eq!(text(file.key_lines(&key)).last().unwrap(), "\"NEW\"=\"1\"");
    assert!(
        String::from_utf8(file.bytes())
            .unwrap()
            .contains("\"NEW\"=\"1\"\n\n[Software")
    );
}

#[test]
fn a_value_is_removed_with_its_continuation_lines() {
    let mut file = file();
    let key = file.key("Environment").unwrap();
    file.remove(file.value(&key, "Data").unwrap());
    let expected = USER_REG.replace("\"Data\"=hex:01,02,\\\n  03,04\n", "");
    assert_eq!(String::from_utf8(file.bytes()).unwrap(), expected);
}

#[test]
fn an_appended_key_follows_one_blank_line_and_the_file_still_ends_in_a_newline() {
    for original in [USER_REG.to_owned(), USER_REG.trim_end().to_owned()] {
        let mut file = RegFile::parse(original.as_bytes());
        file.append_key(r"New\Key", &["#time=0".into(), "\"v\"=\"1\"".into()]);
        let text = String::from_utf8(file.bytes()).unwrap();
        assert_eq!(
            text,
            format!(
                "{}\n\n[New\\\\Key] 0\n#time=0\n\"v\"=\"1\"\n",
                USER_REG.trim_end()
            )
        );
        let key = file.key(r"new\key").unwrap();
        assert_eq!(file.key_lines(&key).len(), 2);
    }
}

#[test]
fn removing_an_appended_key_gives_back_the_file_as_it_was() {
    let mut file = file();
    file.append_key("Added", &["\"v\"=\"1\"".into()]);
    let key = file.key("Added").unwrap();
    file.remove_key(&key);
    assert_eq!(file.bytes(), USER_REG.as_bytes());
}

#[test]
fn a_key_is_removed_with_the_blank_line_before_it() {
    let mut file = file();
    let key = file.key("Environment").unwrap();
    file.remove_key(&key);
    let text = String::from_utf8(file.bytes()).unwrap();
    assert!(
        text.contains("\"ScreenSize\"=dword:0019004b\n\n[Software"),
        "{text}"
    );
    let mut first = RegFile::parse(b"[A] 0\n\"a\"=\"1\"\n\n[B] 0\n");
    let key = first.key("A").unwrap();
    first.remove_key(&key);
    assert_eq!(first.bytes(), b"\n[B] 0\n");
}

#[test]
fn a_file_is_written_whole_and_read_back() {
    let dir = tempdir();
    let path = dir.path().join("user.reg");
    assert_eq!(RegFile::read(&path).unwrap(), None);
    file().write(&path).unwrap();
    assert_eq!(RegFile::read(&path).unwrap(), Some(file()));
    let error = RegFile::read(dir.path()).unwrap_err();
    assert!(error.contains("could not be read"), "{error}");
}

#[test]
fn hex_data_is_wrapped_as_wine_wraps_it() {
    let bytes: Vec<u8> = (0..=99).collect();
    let lines = hex_lines("Blob", &bytes);
    // 22 pairs fit after `"Blob"=hex:`, then 25 on each indented line,
    // each line 77 columns and its `\`, as measured in a bottle Wine saved.
    assert_eq!(lines[0].len(), WRAP_COLUMNS + 1);
    assert!(lines[0].ends_with("15,\\"));
    assert!(lines[1].starts_with("  16,"));
    assert_eq!(lines[1].len(), WRAP_COLUMNS + 1);
    assert!(
        lines
            .iter()
            .take(lines.len() - 1)
            .all(|line| line.ends_with(",\\"))
    );
    let last = lines.last().unwrap();
    assert!(
        last.ends_with("62,63") && last.len() <= WRAP_COLUMNS,
        "{last}"
    );
    let file = RegFile::parse(format!("[A] 0\n{}\n", lines.join("\n")).as_bytes());
    let key = file.key("A").unwrap();
    assert_eq!(
        file.hex_value(file.value(&key, "Blob").unwrap()),
        Some(bytes)
    );
    assert_eq!(hex_lines("Blob", &[]), ["\"Blob\"=hex:"]);
    assert_eq!(hex_lines("Blob", &[0xab]), ["\"Blob\"=hex:ab"]);
}

#[test]
fn the_last_pair_never_wraps_alone() {
    // As the scripts write it: a line is wrapped before a pair that would
    // pass 77 columns, except before the last pair.
    let one = hex_lines("Blob", &[0; 23]);
    assert_eq!(one, [format!("\"Blob\"=hex:{}00", "00,".repeat(22))]);
    assert_eq!(one[0].len(), WRAP_COLUMNS + 2);
    let two = hex_lines("Blob", &[0; 24]);
    assert_eq!(two.len(), 2);
    assert_eq!(two[1], "  00,00");
}

//! Unit tests of what the options say and what is refused, with no terminal started.

use super::*;
use crate::path::OsPath;

fn refused(spawn: Spawn) -> String {
    match command(spawn) {
        Err(PtyError::InvalidInput { reason }) => reason,
        other => panic!("it is refused as invalid input: {other:?}"),
    }
}

fn program(name: &str) -> Spawn {
    Spawn {
        program: Some(OsPath::of(name)),
        ..Spawn::default()
    }
}

#[test]
fn no_options_is_the_default_shell_at_the_crates_default_size() {
    let none = Command {
        program: None,
        args: vec![],
        cwd: None,
        env: BTreeMap::new(),
        rows: 24,
        cols: 80,
    };
    assert_eq!(command(Spawn::default()), Ok(none));
}

#[test]
fn a_command_keeps_its_arguments_directory_environment_and_size() {
    let command = command(Spawn {
        args: Some(vec!["-c".to_owned(), "echo hi".to_owned()]),
        cwd: Some(OsPath::of("/tmp")),
        env: Some(BTreeMap::from([(
            "TERM".to_owned(),
            "xterm-256color".to_owned(),
        )])),
        rows: Some(30),
        cols: Some(100),
        ..program("sh")
    })
    .unwrap();
    assert_eq!(command.program, Some(PathBuf::from("sh")));
    assert_eq!(command.args, ["-c", "echo hi"]);
    assert_eq!(command.cwd, Some(PathBuf::from("/tmp")));
    assert_eq!(
        command.env,
        BTreeMap::from([("TERM".to_owned(), "xterm-256color".to_owned())])
    );
    assert_eq!((command.rows, command.cols), (30, 100));
}

#[test]
fn what_is_not_a_command_is_refused_with_the_option_named() {
    let env = |name: &str, value: &str| Spawn {
        env: Some(BTreeMap::from([(name.to_owned(), value.to_owned())])),
        ..Spawn::default()
    };
    assert_eq!(
        refused(program("")),
        "option \"program\" must be the name or the path of a program"
    );
    assert!(refused(program("a\0b")).contains("NUL"));
    assert!(
        refused(Spawn {
            args: Some(vec!["-l".to_owned()]),
            ..Spawn::default()
        })
        .contains("needs \"program\"")
    );
    assert!(
        refused(Spawn {
            args: Some(vec!["a\0b".to_owned()]),
            ..program("sh")
        })
        .contains("\"args\"")
    );
    assert_eq!(
        refused(Spawn {
            cwd: Some(OsPath::of("")),
            ..Spawn::default()
        }),
        "option \"cwd\" must be the path of a directory"
    );
    assert!(refused(env("A=B", "1")).starts_with("option \"env\" holds a name"));
    assert!(refused(env("", "1")).contains("\"env\""));
    assert!(refused(env("A\0", "1")).contains("\"env\""));
    assert!(refused(env("A", "a\0b")).contains("NUL"));
    assert!(refused(program(&"x".repeat(MAX_TEXT + 1))).contains("longer than"));
    assert!(command(program(&"x".repeat(MAX_TEXT))).is_ok());
    let many = Spawn {
        args: Some(vec![String::new(); MAX_ITEMS + 1]),
        ..program("sh")
    };
    assert!(refused(many).contains("more than"));
    let full = Spawn {
        args: Some(vec![String::new(); MAX_ITEMS]),
        ..program("sh")
    };
    assert!(command(full).is_ok());
    let variables: BTreeMap<String, String> = (0..=MAX_ITEMS)
        .map(|n| (format!("V{n}"), String::new()))
        .collect();
    let many = Spawn {
        env: Some(variables),
        ..program("sh")
    };
    assert!(refused(many).contains("more than"));
}

#[test]
fn a_size_is_whole_numbers_every_platform_holds() {
    assert_eq!(size(1, 32_767), Ok((1, 32_767)));
    for bad in [0, 32_768, u16::MAX] {
        assert!(size(bad, 80).is_err(), "{bad} rows was accepted");
        assert!(size(24, bad).is_err(), "{bad} cols was accepted");
    }
    assert!(
        refused(Spawn {
            rows: Some(0),
            ..Spawn::default()
        })
        .contains("\"rows\"")
    );
    assert!(
        refused(Spawn {
            cols: Some(40_000),
            ..Spawn::default()
        })
        .contains("\"cols\"")
    );
    assert_eq!(
        refused(Spawn {
            cols: Some(0),
            ..Spawn::default()
        }),
        "option \"cols\" must be a whole number from 1 to 32767"
    );
}

#[test]
fn a_directory_that_is_not_there_is_said_so() {
    assert!(existing_dir(&std::env::temp_dir()).is_ok());
    assert!(
        existing_dir(Path::new("/nowhere/neoc-no-such-directory"))
            .unwrap_err()
            .contains("does not exist")
    );
}

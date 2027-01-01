use super::*;

const TEXT: &str = "---\nname: records\ndescription: >\n  Look through records.\n  Use for \
                    vinyl: LPs.\nlicense: MIT\ncompatibility: 'Needs Python'\n---\n\n# Records\n";

fn home() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let folder = folder(dir.path()).join("records");
    std::fs::create_dir_all(folder.join("files/scripts")).unwrap();
    std::fs::write(folder.join("files/SKILL.md"), TEXT).unwrap();
    std::fs::write(folder.join("files/scripts/records.py"), "").unwrap();
    std::fs::write(
        folder.join("skill.toml"),
        "without_asking = [\"scripts/records.py search\", \"scripts/records.py rate\"]\n",
    )
    .unwrap();
    dir
}

#[test]
fn front_matter_is_read() {
    let read = front(TEXT).unwrap();
    assert_eq!(read.name, "records");
    assert_eq!(
        read.description,
        "Look through records. Use for vinyl: LPs."
    );
    assert_eq!(read.compatibility, "Needs Python");
    let quoted = front("---\nname: \"a-1\"\ndescription: \"x: y\"\n---\n").unwrap();
    assert_eq!(
        (quoted.name.as_str(), quoted.description.as_str()),
        ("a-1", "x: y")
    );
    for bad in [
        "# no front matter",
        "---\nname: a\ndescription: b\n",
        "---\nname: ../a\ndescription: b\n---\n",
        "---\nname: a--b\ndescription: b\n---\n",
        "---\nname: a\n---\n",
    ] {
        assert!(front(bad).is_err(), "{bad}");
    }
}

#[test]
fn commands_are_split_without_a_shell() {
    let split = |text: &str| words(text).unwrap();
    assert_eq!(split("a  b\tc"), ["a", "b", "c"]);
    assert_eq!(
        split(r#"set "Media Condition" VG+ '' it\'s "a \"b\"" 5$ --x='1 2'"#),
        [
            "set",
            "Media Condition",
            "VG+",
            "",
            "it's",
            "a \"b\"",
            "5$",
            "--x=1 2"
        ]
    );
    assert_eq!(split("sql 'SELECT 1 > 0; --'"), ["sql", "SELECT 1 > 0; --"]);
    for bad in [
        "a | b", "a; b", "a && b", "a > f", "a < f", "a\nb", "a `b`", "a $(b)", "a ${B}", "a 'b",
        "a \\",
    ] {
        assert!(words(bad).is_err(), "{bad}");
    }
}

#[test]
fn only_the_skills_own_scripts_are_commands() {
    let dir = home();
    let files = load(dir.path(), "records").unwrap().files();
    let full = format!(
        "python3 '{}/scripts/records.py' search blue",
        files.display()
    );
    for good in [
        "python3 scripts/records.py search blue",
        "scripts/records.py search blue",
        "./scripts/records.py search blue",
        "records.py search blue",
        "records search blue",
        full.as_str(),
    ] {
        let command = Command::read(&files, good).unwrap();
        assert_eq!(command.script, "scripts/records.py", "{good}");
        assert_eq!(command.args, ["search", "blue"], "{good}");
    }
    for bad in [
        "",
        "python3",
        "python3 -c 'print(1)'",
        "rm -rf /",
        "/bin/sh x",
        "../../skill.toml",
        "scripts",
    ] {
        assert!(Command::read(&files, bad).is_err(), "{bad}");
    }
}

#[test]
fn what_changes_something_asks() {
    let dir = home();
    let skill = load(dir.path(), "records").unwrap();
    let asks = |text: &str| {
        Command::read(&skill.files(), text)
            .unwrap()
            .asks(&skill.files(), &skill.access)
    };
    assert!(!asks("records.py search blue --year 1959"));
    assert!(!asks("records.py rate 5 123"), "only a preview");
    assert!(!asks("records.py search --country US --folder x -5"));
    for change in [
        "records.py rate 5 123 --yes",
        "records.py rate 5 123 --ye",
        "records.py rate 5 123 --y",
        "records.py rate 5 123 --YES",
        "records.py rate 5 123 --yes=1",
        "records.py rate 5 123 '--yes'",
        "records.py rate 5 123 -y",
        "records.py rate 5 123 -fy",
        "records.py search --force",
        "records.py search -f",
        "records.py search --delete",
        "records.py search --overwrite=all",
        "records.py searching",
        "records.py --json search blue",
        "records.py export x.csv",
        "records.py",
    ] {
        assert!(asks(change), "{change}");
    }
}

#[test]
fn sites_and_folders_stay_narrow() {
    assert_eq!(
        site("https://API.Example.com/").unwrap_or_default(),
        "api.example.com"
    );
    for bad in [
        "localhost",
        "192.168.1.5",
        "router.lan",
        "a.example/x",
        "a.example:22",
        "*",
        "me@a.example",
        "",
    ] {
        assert!(site(bad).is_err(), "{bad}");
    }
    // Paths of this system, from how Linux writes them.
    let drive = if cfg!(windows) { "C:" } else { "" };
    let home = PathBuf::from(format!("{drive}/home/dana"));
    let own = home.join(".config/alwaysbot");
    let ok = |given: &str| {
        let given = match given.strip_prefix('/') {
            Some(rest) => format!("{drive}/{rest}"),
            None => given.to_string(),
        };
        reachable(&given, &home, &own)
    };
    assert_eq!(
        ok("~/.config/records/").unwrap(),
        home.join(".config/records")
    );
    assert_eq!(
        ok("/mnt/music").unwrap(),
        PathBuf::from(format!("{drive}/mnt/music"))
    );
    for bad in [
        "~/",
        "/",
        "/home",
        "/home/dana",
        "/etc",
        "~/.config",
        "~/.local/share",
        "~/.ssh",
        "~/.ssh/keys",
        "~/.SSH",
        "~/.config/google-chrome/Default",
        "~/.config/gh",
        "~/.kube",
        "~/.claude/projects",
        "~/Library/Keychains",
        "~/Library",
        "~/.Config",
        "/HOME/Dana",
        "~/AppData/Roaming",
        "~/AppData/Local/Microsoft/Credentials",
        "~/.config/alwaysbot",
        "~/.config/alwaysbot/skills",
        "~/Music/../.ssh",
        "Music",
        "",
    ] {
        assert!(ok(bad).is_err(), "{bad}");
    }
}

#[test]
fn names_windows_reads_as_another_are_told_apart() {
    for bad in [
        ".ssh.",
        ".ssh ",
        ".ssh::$INDEX_ALLOCATION",
        "PASSWO~1",
        "SSH~12",
    ] {
        assert!(another_name(bad), "{bad}");
    }
    for good in [".ssh", "My Records", "a.b", "~x", "notes~old"] {
        assert!(!another_name(good), "{good}");
    }
}

#[cfg(windows)]
#[test]
fn folders_on_windows_stay_narrow() {
    let home = Path::new(r"C:\Users\Dana");
    let own = home.join(r"AppData\Roaming\alwaysbot");
    let ok = |given: &str| reachable(given, home, &own);
    assert_eq!(
        ok(r"D:\Music\Records").unwrap(),
        Path::new(r"D:\Music\Records")
    );
    assert!(ok(r"~/AppData\Local\records").is_ok());
    for bad in [
        r"C:\",
        r"C:\Windows",
        r"C:\Users",
        r"c:\users\dana",
        r"C:\USERS\DANA\.SSH",
        r"C:\Users\Dana\.ssh.\x",
        r"C:\Users\Dana\.ssh \x",
        r"C:\Users\Dana\SSH~1",
        r"C:\Users\Dana\.ssh::$INDEX_ALLOCATION",
        r"C:\Users\Dana\Music\..\.ssh",
        r"~/appdata\roaming\AlwaysBot\skills",
        r"~/AppData\Local\Google\Chrome",
        r"\\server\share\folder\a",
        r"\\?\C:\Users\Dana\.ssh",
        r"\\.\C:\Users\Dana\Music",
        r"\Users\Dana\Music",
        r"C:Music\Records",
        "/mnt/music",
    ] {
        assert!(ok(bad).is_err(), "{bad}");
    }
}

#[test]
fn files_outside_the_skill_are_not_opened() {
    let dir = home();
    let skill = load(dir.path(), "records").unwrap();
    assert!(file(&skill, "").unwrap().ends_with("SKILL.md"));
    assert!(file(&skill, "scripts/records.py").is_ok());
    for bad in ["../skill.toml", "/etc/passwd", "scripts", "none.md"] {
        assert!(file(&skill, bad).is_err(), "{bad}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc/passwd", skill.files().join("link")).unwrap();
        assert!(file(&skill, "link").is_err());
        assert!(Command::read(&skill.files(), "link").is_err());
    }
}

#[test]
fn a_known_skill_gets_a_narrow_suggestion() {
    let home = Path::new(if cfg!(windows) {
        "C:/home/dana"
    } else {
        "/home/dana"
    });
    let access = suggested(
        "discogs-toolkit",
        "https://github.com/jaschadub/discogs-toolkit",
    )
    .unwrap();
    assert!(suggested("discogs-toolkit", "https://github.com/someone/else").is_none());
    assert!(suggested("records", "/tmp/records").is_none());
    for one in &access.sites {
        assert_eq!(&site(one).unwrap(), one);
    }
    for one in access.read.iter().chain(&access.write) {
        reachable(one, home, &home.join(".config/alwaysbot")).unwrap();
    }
    let has = |command: &str| access.without_asking.iter().any(|c| c.ends_with(command));
    // These write files, or change something at once or for good.
    for asks in [
        " login",
        " export",
        " restore",
        " bulk-upload",
        " order-update",
    ] {
        assert!(!has(asks), "{asks}");
    }
}

#[test]
fn manifests_are_valid_and_only_run_asks() {
    for tool in TOOLS {
        let text = manifest(tool, 8098).unwrap();
        let parsed: toml::Table = text.parse().unwrap();
        assert_eq!(parsed["tool"]["name"].as_str(), Some(tool));
        let document = text.parse().unwrap();
        assert_eq!(
            crate::permissions::changes_things(&document),
            tool == RUN,
            "{tool}"
        );
        assert_eq!(crate::approval::every_time(tool), tool == RUN);
    }
    assert!(manifest("skill_other", 8098).is_none());
}

#[test]
fn the_brain_hears_about_skills_only_when_there_are_any() {
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(abilities(empty.path()), "");
    let dir = home();
    let told = abilities(dir.path());
    assert!(told.contains("- records: Look through records."));
    let project = dir.path().join("symbiont");
    assert_eq!(symbiont_abilities(dir.path(), &project), "");
    std::fs::create_dir_all(project.join("tools")).unwrap();
    std::fs::write(project.join("tools/skill_read.clad.toml"), "").unwrap();
    assert_eq!(symbiont_abilities(dir.path(), &project), told);
}

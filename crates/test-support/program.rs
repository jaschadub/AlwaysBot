//! A real child process for the pipe and timeout tests. Windows does not
//! normally have the Unix commands those tests used to run.
use std::sync::OnceLock;

pub fn program() -> &'static str {
    static PROGRAM: OnceLock<String> = OnceLock::new();
    PROGRAM.get_or_init(|| {
        // Each test binary gets its own copy under Cargo's target directory.
        let path = std::env::current_exe()
            .unwrap()
            .with_extension(format!("child{}", std::env::consts::EXE_SUFFIX));
        let status = std::process::Command::new("rustc")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../test-support/child.rs"
            ))
            .arg("-o")
            .arg(&path)
            .status()
            .expect("run rustc for the test child");
        assert!(status.success(), "could not build the test child");
        path.into_os_string().into_string().unwrap()
    })
}

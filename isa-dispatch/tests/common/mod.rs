use alloc::{
    boxed::Box,
    string::String, //
};
use core::{
    error::Error,
    str::from_utf8, //
};
use std::{
    env::temp_dir,
    ffi::OsStr,
    fs::{
        DirEntry,
        create_dir,
        read_dir,
        read_to_string,
        remove_dir_all, //
    },
    io::Result as IoResult,
    path::{
        Path,
        PathBuf, //
    },
    process::{
        Command,
        Output,
        id, //
    },
    time::{
        SystemTime,
        UNIX_EPOCH, //
    }, //
};

const TARGET: &str = "x86_64-unknown-linux-gnu";

pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new(name: &str) -> Result<Self, Box<dyn Error>> {
        let stamp: u128 = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let path: PathBuf = temp_dir().join(format!("isa-{name}-chain-{}-{stamp}", id()));

        create_dir(&path)?;

        Ok(Self(path))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _result: IoResult<()> = remove_dir_all(&self.0);
    }
}

pub(crate) fn run_chain(app: &Path, target: &Path, locked: bool) -> Result<(), Box<dyn Error>> {
    let mut cargo: Command = Command::new(env!("CARGO"));
    cargo.args([
        "run",
        "--release",
        "--target",
        TARGET,
        "--offline",
        "-j",
        "1",
    ]);

    if locked {
        cargo.arg("--locked");
    }

    // The inner Cargo build has its own target directory. It inherits the
    // outer test's CPU affinity and does not acquire the outer build lock again.
    let output: Output = cargo
        .current_dir(app)
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_INCREMENTAL", "0")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env(
            "RUSTFLAGS",
            "-C target-cpu=x86-64 -C symbol-mangling-version=v0 --emit=mir,asm",
        )
        .env("ISA_DISPATCH_MAX", "x86_64=v3")
        .env("ISA_DISPATCH_FIXED", "0")
        .env_remove("ISA_DISPATCH_X86_MAX")
        .env_remove("ISA_DISPATCH_X86_FIXED")
        .output()?;

    assert!(
        output.status.success(),
        "cascade in {} failed\n{}\n{}",
        app.display(),
        from_utf8(&output.stdout)?,
        from_utf8(&output.stderr)?,
    );

    Ok(())
}

pub(crate) fn assert_specialized_calls(
    target: &Path,
    app_crate: &str,
    mid_crate: &str,
) -> IoResult<()> {
    let artifacts: PathBuf = target.join(TARGET).join("release");

    for (krate, caller, callee) in [(app_crate, "top", "middle"), (mid_crate, "middle", "leaf")] {
        let bridge: String = format!("__isa_bridge_{callee}::<");
        let mir_call: bool =
            has_artifact_match(&artifacts, krate, "mir", &|mir: &str| mir.contains(&bridge))?;

        assert!(mir_call, "MIR: {krate}::{caller} does not call {bridge}");

        let caller_len: usize = caller.len();

        for level in 1..=3 {
            let label: String = format!("{caller_len}{caller}13___isa_level_{level}:\n");
            let asm_body: bool = has_artifact_match(&artifacts, krate, "s", &|asm: &str| {
                let Some((_, after_label)) = asm.split_once(&label) else {
                    return false;
                };
                let (body, _): (&str, &str) = after_label
                    .split_once("\n\t.size\t")
                    .expect("expected an ELF function size directive");

                assert_no_dispatch(body, krate, caller, level);
                true
            })?;

            assert!(asm_body, "ASM: missing {krate}::{caller} V{level}");
        }
    }

    Ok(())
}

fn assert_no_dispatch(body: &str, krate: &str, caller: &str, level: u8) {
    for line in body.lines() {
        let Some((instruction, operand)) = line.trim().split_once(char::is_whitespace) else {
            continue;
        };
        if !matches!(instruction, "call" | "callq" | "jmp" | "jmpq") {
            continue;
        }

        let operand: &str = operand.trim_start();

        assert!(
            operand.starts_with(".L"),
            "ASM: unexpected transfer in {krate}::{caller} V{level}: {line}",
        );
    }
}

fn has_artifact_match(
    directory: &Path,
    name: &str,
    extension: &str,
    matches: &impl Fn(&str) -> bool,
) -> IoResult<bool> {
    for entry in read_dir(directory)? {
        let entry: DirEntry = entry?;
        let path: PathBuf = entry.path();

        if entry.file_type()?.is_dir() {
            if has_artifact_match(&path, name, extension, matches)? {
                return Ok(true);
            }
        } else if path.extension().and_then(OsStr::to_str) == Some(extension)
            && path
                .file_stem()
                .and_then(OsStr::to_str)
                .is_some_and(|file: &str| {
                    file == name
                        || file
                            .strip_prefix(name)
                            .is_some_and(|suffix: &str| suffix.starts_with('-'))
                })
            && matches(&read_to_string(&path)?)
        {
            return Ok(true);
        }
    }

    Ok(false)
}

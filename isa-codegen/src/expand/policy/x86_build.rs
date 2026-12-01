//! AVX-512 build guarantees hidden from `cfg(target_feature)` on Rust < 1.89.

use isa_core::profiles::{
    compiler::BUILTIN_X86_64_TARGETS,
    x86::FEATURES, //
};
use std::{
    env::args_os,
    ffi::OsStr, //
};

pub(super) fn legacy_v4() -> bool {
    legacy_v4_from_args(
        args_os().skip(1),
        BUILTIN_X86_64_TARGETS.unwrap_or_default(),
    )
}

fn legacy_v4_from_args(
    arguments: impl IntoIterator<Item = impl AsRef<OsStr>>,
    builtin_targets: &str,
) -> bool {
    let mut named_v4: bool = false;
    let mut enabled: u8 = 0;
    let mut required: u8 = 0;

    let v3: &str = FEATURES[2];
    let v4: &str = FEATURES[3];
    let extensions = v4.split(',').skip(v3.split(',').count()).enumerate();

    for (index, _) in extensions.clone() {
        required |= 1 << index;
    }

    let mut arguments = arguments.into_iter();

    while let Some(argument) = arguments.next() {
        let Some(argument) = argument.as_ref().to_str() else {
            return false;
        };

        if argument.starts_with('@') {
            return false;
        }

        let separated = if matches!(argument, "-C" | "--codegen" | "--target") {
            arguments.next()
        } else {
            None
        };
        let value: Option<&str> = separated.as_ref().and_then(|value| value.as_ref().to_str());

        let target: Option<&str> = if argument == "--target" {
            value
        } else {
            argument.strip_prefix("--target=")
        };

        // A custom target can override the feature set of its selected CPU.
        if let Some(target) = target {
            if !builtin_targets
                .split(',')
                .any(|builtin: &str| builtin == target)
            {
                return false;
            }

            continue;
        }

        let option: Option<&str> = value.or_else(|| {
            argument
                .strip_prefix("-C")
                .or_else(|| argument.strip_prefix("--codegen="))
        });

        let Some((name, value)) = option.and_then(|option: &str| option.split_once('=')) else {
            continue;
        };

        match name {
            "target-cpu" => named_v4 = value == "x86-64-v4",
            "target-feature" => {
                for toggle in value.split(',') {
                    if toggle.starts_with('-') && toggle != "-crt-static" {
                        // A disable can also clear dependent LLVM features.
                        // The old compiler's cfg cannot confirm their final state.
                        return false;
                    }

                    if let Some(feature) = toggle.strip_prefix('+') {
                        if let Some((index, _)) =
                            extensions.clone().find(|&(_, name)| name == feature)
                        {
                            enabled |= 1 << index;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    named_v4 || enabled == required
}

#[cfg(test)]
mod tests {
    use super::legacy_v4_from_args;

    const BUILTINS: &str = "x86_64-apple-darwin,x86_64-unknown-linux-gnu";

    #[test]
    fn accepts_only_proven_legacy_v4_features() {
        assert!(legacy_v4_from_args(["-Ctarget-cpu=x86-64-v4"], BUILTINS));
        assert!(legacy_v4_from_args(
            [
                "--target",
                "x86_64-unknown-linux-gnu",
                "--codegen",
                "target-feature=+avx512f,+avx512cd",
                "-C",
                "target-feature=+avx512bw,+avx512vl,+avx512dq",
            ],
            BUILTINS
        ));
        assert!(!legacy_v4_from_args(["-Ctarget-cpu=native"], BUILTINS));
        assert!(!legacy_v4_from_args(
            ["-Ctarget-feature=+avx512f"],
            BUILTINS
        ));
    }

    #[test]
    fn does_not_assume_hidden_features_when_flags_can_override_them() {
        for override_arg in [
            "--codegen=target-cpu=x86-64-v3",
            "-Ctarget-feature=+aes,-avx512vl",
            "@target-flags",
            "--target=custom.json",
            "--target=x86_64-custom-linux-gnu",
        ] {
            assert!(!legacy_v4_from_args(
                ["-Ctarget-cpu=x86-64-v4", override_arg],
                BUILTINS
            ));
        }
    }
}

//! Identical code folding settings visible to the current rustc invocation.

use std::{
    env::args_os,
    ffi::OsString, //
};

#[derive(Clone, Copy, Default)]
enum Mode {
    #[default]
    Unspecified,
    Off,
    Safe,
    SafeThunks,
    All,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Linker {
    #[default]
    Other,
    Lld,
    Gold,
}

#[derive(Default)]
pub(super) struct Options {
    addrsig: bool,
    optimized: bool,
    elf: Mode,
    macho: Mode,
    coff: Mode,
    linker: Linker,
    driver_linker: Option<Linker>,
}

impl Options {
    pub(super) fn read() -> Self {
        Self::from_args(
            args_os()
                .skip(1)
                .map(|argument: OsString| argument.into_string().unwrap_or_default()),
        )
    }

    pub(super) fn elf_warning(&self) -> Option<&'static str> {
        match self.elf {
            Mode::All => None,
            Mode::Safe if self.addrsig || self.linker() == Linker::Gold => None,
            Mode::Safe => {
                Some("ELF safe ICF was requested, but -Cllvm-args=-addrsig was not detected")
            }
            Mode::Off => Some("ELF ICF is disabled by --icf=none"),
            Mode::Unspecified | Mode::SafeThunks => Some(
                "ELF ICF settings were not detected. With LLD, use --icf=safe and -Cllvm-args=-addrsig",
            ),
        }
    }

    pub(super) fn macho_warning(&self) -> Option<&'static str> {
        match self.macho {
            Mode::All => None,
            Mode::Safe | Mode::SafeThunks if self.addrsig => None,
            Mode::Safe | Mode::SafeThunks => {
                Some("Mach-O safe ICF was requested, but -Cllvm-args=-addrsig was not detected")
            }
            Mode::Off => Some("Mach-O code folding is disabled by a linker argument"),
            Mode::Unspecified if self.linker() != Linker::Lld => None,
            Mode::Unspecified => {
                Some("Mach-O code folding settings were not detected. Check the selected linker")
            }
        }
    }

    pub(super) fn coff_warning(&self, msvc: bool) -> Option<&'static str> {
        match self.coff {
            Mode::All => None,
            Mode::Safe if self.addrsig => None,
            Mode::Safe => {
                Some("COFF safe ICF was requested, but -Cllvm-args=-addrsig was not detected")
            }
            Mode::Off => Some("COFF ICF is disabled by a linker argument"),
            // rustc sets /OPT:REF,ICF for optimized MSVC links and
            // /OPT:REF,NOICF at opt-level=0.
            Mode::Unspecified if msvc && self.optimized => None,
            Mode::Unspecified if msvc => Some(
                "MSVC ICF settings were not detected. Unoptimized links normally disable ICF. Use /OPT:ICF to enable it",
            ),
            Mode::Unspecified | Mode::SafeThunks => Some(
                "COFF ICF settings were not detected. Check the linker's defaults or specify /OPT:ICF with link.exe or lld-link",
            ),
        }
    }

    fn linker(&self) -> Linker {
        self.driver_linker.unwrap_or(self.linker)
    }

    fn from_args(arguments: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        let mut options: Self = Self::default();
        let mut arguments = arguments.into_iter();

        while let Some(argument) = arguments.next() {
            let argument: &str = argument.as_ref();

            if argument == "-O" {
                options.optimized = true;
            } else if matches!(argument, "-C" | "--codegen") {
                if let Some(option) = arguments.next() {
                    options.record_codegen_option(option.as_ref());
                }
            } else if let Some(option) = argument
                .strip_prefix("-C")
                .or_else(|| argument.strip_prefix("--codegen="))
            {
                options.record_codegen_option(option);
            }
        }

        options
    }

    fn record_codegen_option(&mut self, option: &str) {
        let Some((name, value)) = option.split_once('=') else {
            return;
        };

        match name {
            "opt-level" => self.optimized = value != "0",
            "llvm-args" => {
                for argument in value.split_whitespace() {
                    match argument
                        .strip_prefix("--")
                        .or_else(|| argument.strip_prefix('-'))
                    {
                        Some("addrsig" | "addrsig=1" | "addrsig=true") => self.addrsig = true,
                        Some("addrsig=0" | "addrsig=false") => self.addrsig = false,
                        _ => {}
                    }
                }
            }
            "link-arg" => self.record_link_argument(value),
            "link-args" => {
                for argument in value.split_whitespace() {
                    self.record_link_argument(argument);
                }
            }
            "linker" => self.linker = linker_name(value),
            "linker-flavor" if matches!(value, "darwin-lld" | "darwin-lld-cc") => {
                self.linker = Linker::Lld;
            }
            _ => {}
        }
    }

    fn record_link_argument(&mut self, argument: &str) {
        if let Some(linker) = argument.strip_prefix("-fuse-ld=") {
            self.driver_linker = Some(linker_name(linker));
            return;
        }

        if let Some(options) = argument.strip_prefix("-Wl,") {
            for option in options.split(',') {
                self.record_link_option(option);
            }
        } else {
            self.record_link_option(argument);
        }
    }

    fn record_link_option(&mut self, option: &str) {
        // GNU-style options also reach COFF through the MinGW LLD driver.
        match option {
            "--icf=none" => self.record_gnu_icf(Mode::Off),
            "--icf=safe" => self.record_gnu_icf(Mode::Safe),
            "--icf=all" => self.record_gnu_icf(Mode::All),
            "--icf=safe_thunks" => self.macho = Mode::SafeThunks,
            "-no_deduplicate" => self.macho = Mode::Off,
            _ => self.record_coff_opt(option),
        }
    }

    fn record_gnu_icf(&mut self, mode: Mode) {
        self.elf = mode;
        self.macho = mode;
        self.coff = mode;
    }

    fn record_coff_opt(&mut self, option: &str) {
        let Some((prefix, settings)) = option.split_once(':') else {
            return;
        };

        if !prefix.eq_ignore_ascii_case("/opt") && !prefix.eq_ignore_ascii_case("-opt") {
            return;
        }

        for setting in settings.split(',') {
            let mode: &str = setting.split_once('=').map_or(setting, |(mode, _)| mode);

            self.coff = if mode.eq_ignore_ascii_case("icf") {
                Mode::All
            } else if mode.eq_ignore_ascii_case("safeicf") {
                Mode::Safe
            } else if mode.eq_ignore_ascii_case("noicf") {
                Mode::Off
            } else {
                self.coff
            };
        }
    }
}

fn linker_name(path: &str) -> Linker {
    let name: &str = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let name: &str = name.strip_suffix(".exe").unwrap_or(name);

    match name {
        "gold" | "ld.gold" => Linker::Gold,
        _ if name.ends_with("-ld.gold") => Linker::Gold,
        "lld" | "ld.lld" | "ld64.lld" | "lld-link" | "rust-lld" => Linker::Lld,
        _ => Linker::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::Options;

    #[test]
    fn elf_safe_requires_llvm_metadata_and_linker_mode() {
        let llvm: &str = "llvm-args=--addrsig";
        let linker: &str = "link-arg=-Wl,--gc-sections,--icf=safe";

        assert!(Options::from_args(["-C", llvm]).elf_warning().is_some());
        assert!(Options::from_args(["-C", linker]).elf_warning().is_some());

        let complete: Options = Options::from_args(["-C", llvm, "--codegen", linker]);

        assert!(complete.elf_warning().is_none());
        assert!(complete.macho_warning().is_none());
    }

    #[test]
    fn llvm_and_linker_switches_use_last_setting() {
        let first: [&str; 2] = [
            "-Cllvm-args=-addrsig",
            "--codegen=link-args=-Wl,--gc-sections --icf=safe",
        ];
        let disabled_metadata: Options =
            Options::from_args(first.into_iter().chain(["-Cllvm-args=-addrsig=false"]));
        assert!(disabled_metadata.elf_warning().is_some());

        let disabled_linker: Options =
            Options::from_args(first.into_iter().chain(["-Clink-arg=-Wl,--icf=none"]));
        assert!(disabled_linker.elf_warning().is_some());

        let all: Options = Options::from_args(["-Clink-arg=--icf=none", "-Clink-arg=--icf=all"]);
        assert!(all.elf_warning().is_none());
    }

    #[test]
    fn coff_opt_supports_combined_options_and_overrides() {
        let enabled: &str = "-Clink-arg=/OpT:REF,ICF=2,LBR";
        assert!(Options::from_args([enabled]).coff_warning(true).is_none());
        assert!(
            Options::from_args([enabled, "-Clink-arg=/opt:noicf"])
                .coff_warning(true)
                .is_some()
        );
        assert!(
            Options::from_args(["-Clink-arg=/OPT:SAFEICF", "-Cllvm-args=-addrsig"])
                .coff_warning(true)
                .is_none()
        );
        assert!(
            Options::from_args(["-Clink-arg=/OPT:SAFEICF"])
                .coff_warning(true)
                .is_some()
        );
        assert!(Options::default().coff_warning(true).is_some());
        assert!(Options::default().coff_warning(false).is_some());
    }

    #[test]
    fn msvc_defaults_use_rustc_optimization_level() {
        assert!(
            Options::from_args(["-O", "-Copt-level=0"])
                .coff_warning(true)
                .is_some()
        );
        assert!(
            Options::from_args(["-Copt-level=0", "-O"])
                .coff_warning(true)
                .is_none()
        );
        assert!(
            Options::from_args(["-Copt-level=s"])
                .coff_warning(true)
                .is_none()
        );
        assert!(
            Options::from_args(["-Copt-level=3", "-Clink-arg=/OPT:NOICF"])
                .coff_warning(true)
                .is_some()
        );
    }

    #[test]
    fn macho_no_deduplicate_disables_folding() {
        let all: &str = "-Clink-arg=--icf=all";
        let disabled: &str = "-Clink-arg=-Wl,-no_deduplicate";

        assert!(
            Options::from_args([all, disabled])
                .macho_warning()
                .is_some()
        );
        assert!(
            Options::from_args([disabled, all])
                .macho_warning()
                .is_none()
        );
    }

    #[test]
    fn linker_defaults_and_metadata_are_format_specific() {
        assert!(Options::default().macho_warning().is_none());

        let lld: Options = Options::from_args(["-Clinker=/opt/bin/ld64.lld"]);
        assert!(lld.macho_warning().is_some());

        let compatible: Options = Options::from_args(["-Clink-args=-fuse-ld=gold -Wl,--icf=safe"]);

        assert!(compatible.elf_warning().is_none());
        assert!(compatible.macho_warning().is_some());
    }
}

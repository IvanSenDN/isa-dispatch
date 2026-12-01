//! Source provenance for the direct libraries selected by rustc.

use alloc::{
    borrow::Cow,
    boxed::Box,
    collections::BTreeMap,
    string::String,
    vec::Vec, //
};
use core::{
    iter::once,
    mem::MaybeUninit,
    slice::from_raw_parts,
    sync::atomic::{
        AtomicBool,
        Ordering::Relaxed, //
    }, //
};
use std::{
    env::args_os,
    ffi::{
        OsStr,
        OsString, //
    },
    fs::{
        canonicalize,
        metadata,
        read_to_string, //
    },
    path::{
        Path,
        PathBuf, //
    },
    sync::OnceLock, //
};

use crate::bridge::ENV_PREFIX;

const EXTERN_ENV_PREFIX: &str = "ISA_DISPATCH_EXTERN_V1_";
const MAX_DEP_INFO_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Default, Eq, PartialEq)]
pub(super) struct Artifacts(BTreeMap<Box<str>, Option<ArtifactPaths>>);

#[derive(Debug, Eq, PartialEq)]
enum ArtifactPaths {
    One(PathBuf),
    Pair { metadata: PathBuf, library: PathBuf },
}

impl ArtifactPaths {
    fn parts(&self) -> (&Path, Option<&Path>) {
        match self {
            Self::One(path) => (path, None),
            Self::Pair { metadata, library } => (metadata, Some(library)),
        }
    }

    fn iter(&self) -> impl Iterator<Item = &Path> {
        let (primary, companion): (&Path, Option<&Path>) = self.parts();

        once(primary).chain(companion)
    }

    fn with(self, path: &Path) -> Option<Self> {
        if self.iter().any(|previous: &Path| previous == path) {
            return Some(self);
        }

        let Self::One(previous) = self else {
            return None;
        };

        // Cargo can pass metadata and code from the same compilation unit.
        if previous.parent() != path.parent() || previous.file_stem() != path.file_stem() {
            return None;
        }

        let (metadata, library): (PathBuf, PathBuf) = match (
            previous.extension().and_then(OsStr::to_str),
            path.extension().and_then(OsStr::to_str),
        ) {
            (Some("rmeta"), Some("rlib")) => (previous, path.to_path_buf()),
            (Some("rlib"), Some("rmeta")) => (path.to_path_buf(), previous),
            _ => return None,
        };

        Some(Self::Pair { metadata, library })
    }

    fn has_rules(&self, text: &str) -> bool {
        self.iter().all(|artifact: &Path| {
            artifact
                .to_str()
                .is_some_and(|name: &str| has_rule(text, name))
        })
    }
}

pub(super) struct CompiledDependency {
    pub(super) directory: PathBuf,
    pub(super) runtime_alias: Box<str>,
    pub(super) dep_info: PathBuf,
    pub(super) artifacts: Artifacts,
}

impl Artifacts {
    pub(super) fn current() -> &'static Self {
        static CURRENT: OnceLock<Artifacts> = OnceLock::new();

        CURRENT.get_or_init(|| Self::from_args(args_os().skip(1)))
    }

    fn from_args(arguments: impl IntoIterator<Item = OsString>) -> Self {
        let mut artifacts: Self = Self::default();
        let mut arguments = arguments.into_iter();

        while let Some(argument) = arguments.next() {
            let Ok(argument) = argument.into_string() else {
                continue;
            };

            if argument == "--extern" {
                if let Some(value) = arguments
                    .next()
                    .and_then(|value: OsString| value.into_string().ok())
                {
                    artifacts.insert(&value);
                }
            } else if let Some(value) = argument.strip_prefix("--extern=") {
                artifacts.insert(value);
            }
        }

        artifacts
    }

    fn insert(&mut self, value: &str) {
        let Some((alias, path)) = value.split_once('=') else {
            return;
        };

        if !identifier(alias) || path.is_empty() {
            return;
        }

        self.insert_path(alias, Path::new(path));
    }

    fn insert_path(&mut self, alias: &str, path: &Path) {
        if let Some(previous) = self.0.get_mut(alias) {
            *previous = previous
                .take()
                .and_then(|paths: ArtifactPaths| paths.with(path));
        } else {
            self.0.insert(
                Box::from(alias),
                Some(ArtifactPaths::One(path.to_path_buf())),
            );
        }
    }

    // Use dep-info next to the exact artifacts selected by rustc. Both rules
    // must be present in one receipt when Cargo passes a metadata and code pair.
    pub(super) fn lookup(&self, alias: &str, expected_package: &str) -> Option<CompiledDependency> {
        let paths: &ArtifactPaths = self.0.get(alias)?.as_ref()?;
        let (artifact, _): (&Path, Option<&Path>) = paths.parts();

        if !matches!(artifact.extension()?.to_str()?, "rmeta" | "rlib") {
            return None;
        }

        let stem: &str = artifact.file_stem()?.to_str()?.strip_prefix("lib")?;
        let dep_info: PathBuf = artifact.with_file_name(stem).with_extension("d");

        if metadata(&dep_info).ok()?.len() > MAX_DEP_INFO_BYTES {
            return None;
        }

        let text: String = read_to_string(&dep_info).ok()?;

        if !paths.has_rules(&text) {
            return None;
        }

        let (directory, runtime_alias): (PathBuf, Box<str>) = provenance(&text, expected_package)?;

        Some(CompiledDependency {
            directory,
            runtime_alias,
            dep_info: canonicalize(dep_info).ok()?,
            artifacts: Self::from_dep_info(&text),
        })
    }

    // Recover the producer's own extern aliases and artifact paths so discovery
    // can follow its registry dependencies one package at a time.
    fn from_dep_info(text: &str) -> Self {
        let mut artifacts: Self = Self::default();
        let markers = env_dependencies(text).filter_map(|line: &str| {
            let name: &str = line.split_once('=').map_or(line, |(name, _)| name);
            name.strip_prefix(EXTERN_ENV_PREFIX)
        });

        for marker in markers {
            let Some((alias, encoded)) = marker.rsplit_once('_') else {
                continue;
            };

            if !identifier(alias) {
                continue;
            }

            if let Some(path) = decode_path(encoded).filter(|path: &PathBuf| path.is_absolute()) {
                artifacts.insert_path(alias, &path);
            }
        }

        artifacts
    }

    fn dependency_markers(&self) -> Box<[String]> {
        let mut markers: Vec<String> = Vec::new();

        for (alias, paths) in &self.0 {
            let Some(paths) = paths else {
                continue;
            };

            for artifact in paths.iter() {
                if !matches!(
                    artifact.extension().and_then(OsStr::to_str),
                    Some("rmeta" | "rlib")
                ) || !artifact.is_absolute()
                {
                    continue;
                }

                if let Some(path) = artifact.to_str() {
                    markers.push(encode_link(alias, path));
                }
            }
        }

        markers.into_boxed_slice()
    }
}

// One unconditional expansion suffices to put the active extern graph into
// rustc's dep-info. Conditional sites leave that opportunity available.
pub(crate) fn extern_markers(conditional: bool) -> &'static [String] {
    static MARKERS: OnceLock<Box<[String]>> = OnceLock::new();
    static EMITTED: AtomicBool = AtomicBool::new(false);

    if EMITTED.load(Relaxed) || (!conditional && EMITTED.swap(true, Relaxed)) {
        return &[];
    }

    MARKERS.get_or_init(|| Artifacts::current().dependency_markers())
}

fn encode_link(alias: &str, artifact: &str) -> String {
    let hex_len: usize = artifact.len() * 2;
    let mut marker: Vec<u8> =
        Vec::with_capacity(EXTERN_ENV_PREFIX.len() + alias.len() + 1 + hex_len);
    marker.extend_from_slice(EXTERN_ENV_PREFIX.as_bytes());
    marker.extend_from_slice(alias.as_bytes());
    marker.push(b'_');

    let total_len: usize = marker.len() + hex_len;
    let hex: &mut [MaybeUninit<u8>] = &mut marker.spare_capacity_mut()[..hex_len];

    for (&byte, pair) in artifact.as_bytes().iter().zip(hex.chunks_exact_mut(2)) {
        pair[0].write(hex_ascii(byte >> 4));
        pair[1].write(hex_ascii(byte & 0x0f));
    }

    // SAFETY: Each input byte initializes its two output bytes. The prefix
    // comes from valid strs and the appended hex digits are ASCII.
    unsafe {
        marker.set_len(total_len);
        String::from_utf8_unchecked(marker)
    }
}

fn hex_ascii(nibble: u8) -> u8 {
    nibble + b'0' + (b'a' - b'0' - 10) * u8::from(nibble > 9)
}

fn decode_path(encoded: &str) -> Option<PathBuf> {
    let digits: &[u8] = encoded.as_bytes();

    if digits.len() % 2 != 0 {
        return None;
    }

    let byte_count: usize = digits.len() / 2;
    let pair_ptr: *const [u8; 2] = digits.as_ptr().cast();
    // SAFETY: The full slice is split into pairs with byte alignment.
    let pairs: &[[u8; 2]] = unsafe { from_raw_parts(pair_ptr, byte_count) };
    let mut bytes: Vec<u8> = Vec::with_capacity(byte_count);
    let mut nibbles: u8 = 0;

    for (&pair, byte) in pairs
        .iter()
        .zip(&mut bytes.spare_capacity_mut()[..byte_count])
    {
        let pair: u16 = u16::from_le_bytes(pair);
        let high: u8 = hex_nibble(pair as u8);
        let low: u8 = hex_nibble((pair >> 8) as u8);
        nibbles |= high | low;
        byte.write(high << 4 | low);
    }

    if nibbles > 0x0f {
        return None;
    }

    // SAFETY: There is one initialized output byte per input pair.
    unsafe { bytes.set_len(byte_count) };

    String::from_utf8(bytes).ok().map(PathBuf::from)
}

// The high bit of the sentinel survives the reduction across all digits.
fn hex_nibble(byte: u8) -> u8 {
    let decimal: u8 = byte.wrapping_sub(b'0');
    let alphabetic: u8 = (byte | 0x20).wrapping_sub(b'a');

    if decimal < 10 {
        decimal
    } else if alphabetic < 6 {
        alphabetic + 10
    } else {
        u8::MAX
    }
}

fn has_rule(text: &str, artifact: &str) -> bool {
    text.lines().any(|line: &str| {
        line.strip_prefix(artifact)
            .is_some_and(|rest: &str| rest.starts_with(": "))
    })
}

fn provenance(text: &str, expected_package: &str) -> Option<(PathBuf, Box<str>)> {
    let env = || env_dependencies(text);
    let mut package = env().filter_map(|line: &str| line.strip_prefix("CARGO_PKG_NAME="));

    if package.next()? != expected_package || package.next().is_some() {
        return None;
    }

    let mut aliases = env()
        .map(|line: &str| line.split_once('=').map_or(line, |(name, _)| name))
        .filter_map(|name: &str| name.strip_prefix(ENV_PREFIX));
    let runtime: &str = aliases.next()?;

    if aliases.next().is_some() || !identifier(runtime) {
        return None;
    }

    let mut directories = env().filter_map(|line: &str| line.strip_prefix("CARGO_MANIFEST_DIR="));
    let directory: Cow<'_, str> = unescape_env(directories.next()?)?;
    let path: &Path = Path::new(directory.as_ref());

    if directories.next().is_some() || !path.is_absolute() || !path.join("Cargo.toml").is_file() {
        return None;
    }

    Some((canonicalize(path).ok()?, Box::from(runtime)))
}

fn env_dependencies(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .filter_map(|line: &str| line.strip_prefix("# env-dep:"))
}

fn identifier(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte: u8| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn unescape_env(value: &str) -> Option<Cow<'_, str>> {
    if !value.contains('\\') {
        return Some(Cow::Borrowed(value));
    }

    let mut decoded: String = String::with_capacity(value.len());
    let mut chars = value.chars();

    while let Some(character) = chars.next() {
        if character != '\\' {
            decoded.push(character);
            continue;
        }

        decoded.push(match chars.next()? {
            '\\' => '\\',
            'n' => '\n',
            'r' => '\r',
            _ => return None,
        });
    }

    Some(Cow::Owned(decoded))
}

#[cfg(test)]
mod tests;

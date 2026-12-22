//! Packs an app into one `.omni` file, and checks and unpacks it again.
//!
//! A bundle (format 1) is a tar archive:
//!
//! ```text
//! hello_world-0.1.0.omni
//! ├── omnirt-bundle.json     the index: the format version, and every file's size and BLAKE3 hash
//! ├── omnirt-signature.json  optional Ed25519 signature over the index digest
//! ├── app.toml
//! └── hello.wasm             the entry named in app.toml
//! ```
//!
//! The index always comes first, followed optionally by `omnirt-signature.json` for signed
//! bundles, and then the files in order of their paths. Every tar header is written the
//! same way (mode 0644, owner 0, time 0), so packing the same app twice gives the same
//! bytes. The bundle's [`Digest`] is the BLAKE3 hash of the index, which lists the hash of
//! every file, so it changes if any byte of any file does (and stays the same when a bundle
//! is signed).
//!
//! [`Bundle::read`] checks everything before anything is used: the index comes first, any
//! signature is strictly verified against the index digest, the index lists exactly the
//! application files present, every hash matches, and every path stays inside the bundle.
//!
//! The full format is in `docs/application-format.md`.

mod signing;

use std::collections::{BTreeMap, btree_map::Entry};
use std::fmt;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use omnirt_manifest::{Manifest, ManifestError};
use serde::{Deserialize, Serialize};

pub use signing::{BundleSignature, PublicKey, SIGNATURE_PATH, SigningKey, parse_trusted_keys};

/// The bundle format this crate writes and reads.
pub const FORMAT_VERSION: u32 = 1;
/// The name of the index, the first file in every bundle.
pub const INDEX_PATH: &str = "omnirt-bundle.json";
/// The name of the manifest inside a bundle.
pub const MANIFEST_PATH: &str = "app.toml";
/// The most bytes of files a bundle may hold.
pub const MAX_BUNDLE_BYTES: u64 = 64 * 1024 * 1024;

/// Why a bundle couldn't be made, read, signed or unpacked.
#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    /// A file couldn't be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: io::Error,
    },
    /// The bundle is damaged, or breaks one of the format's rules.
    #[error("not a valid bundle: {0}")]
    Invalid(String),
    /// A file's contents don't match the hash in the index.
    #[error("`{0}` doesn't match its hash in the index: the bundle is corrupted or was changed")]
    HashMismatch(String),
    /// The bundle's Ed25519 signature is invalid or does not match the bundle contents.
    #[error("invalid bundle signature: {0}")]
    InvalidSignature(String),
    /// A public or private signing key is invalid.
    #[error("invalid key: {0}")]
    InvalidKey(String),
    /// `app.toml` is invalid.
    #[error(transparent)]
    Manifest(#[from] ManifestError),
    /// The entry named in `app.toml` is missing.
    #[error("app.toml names `{0}` as the entry, but it's not in the app")]
    NoEntry(String),
}

fn invalid(message: impl fmt::Display) -> BundleError {
    BundleError::Invalid(message.to_string())
}

/// The BLAKE3 hash that identifies a bundle's contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Digest(blake3::Hash);

impl Digest {
    /// The raw 32-byte BLAKE3 digest.
    pub fn as_bytes(&self) -> &[u8; 32] {
        self.0.as_bytes()
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "blake3:{}", self.0.to_hex())
    }
}

/// The index stored as the first file of every bundle.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    format: u32,
    files: Vec<IndexEntry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct IndexEntry {
    path: String,
    size: u64,
    blake3: String,
}

/// A checked app: its manifest, every file, and an optional verified signature, held in
/// memory.
#[derive(Clone, Debug)]
pub struct Bundle {
    manifest: Manifest,
    files: BTreeMap<String, Vec<u8>>,
    signature: Option<BundleSignature>,
}

impl Bundle {
    /// Collects the manifest, its entry module and any regular files under `assets/`.
    pub fn from_dir(dir: impl AsRef<Path>) -> Result<Self, BundleError> {
        let dir = dir.as_ref();
        let mut total = 0;
        let path = dir.join(MANIFEST_PATH);
        let size = fs::metadata(&path)
            .map_err(|source| file_error(&path, source))?
            .len();
        let manifest_bytes = read_app_file(&path, size, &mut total)?;
        let manifest = Manifest::from_slice(&manifest_bytes)?;
        check_path(&manifest.entry)?;
        let mut files = BTreeMap::from([(MANIFEST_PATH.to_owned(), manifest_bytes)]);

        collect_folder(dir, "assets", &mut files, &mut total)?;
        if let Entry::Vacant(entry) = files.entry(manifest.entry) {
            let path = dir.join(entry.key());
            let size = fs::metadata(&path)
                .ok()
                .filter(fs::Metadata::is_file)
                .ok_or_else(|| BundleError::NoEntry(entry.key().clone()))?
                .len();
            let bytes = read_app_file(&path, size, &mut total)?;
            entry.insert(bytes);
        }
        Self::from_files(files)
    }

    /// Makes a bundle from files already in memory, keyed by their path in the bundle.
    pub fn from_files(files: BTreeMap<String, Vec<u8>>) -> Result<Self, BundleError> {
        for path in files.keys() {
            check_path(path)?;
        }
        let total: u64 = files.values().map(|data| data.len() as u64).sum();
        if total > MAX_BUNDLE_BYTES {
            return Err(invalid(format!(
                "it holds {total} bytes of files; the most is {MAX_BUNDLE_BYTES}"
            )));
        }
        let manifest_bytes = files
            .get(MANIFEST_PATH)
            .ok_or_else(|| invalid("there is no app.toml"))?;
        let manifest = Manifest::from_slice(manifest_bytes)?;
        if !files.contains_key(&manifest.entry) {
            return Err(BundleError::NoEntry(manifest.entry));
        }
        Ok(Self {
            manifest,
            files,
            signature: None,
        })
    }

    /// The app's manifest.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The app's WebAssembly module.
    pub fn wasm(&self) -> &[u8] {
        // `from_files` checked that the entry is there.
        self.files
            .get(&self.manifest.entry)
            .map_or(&[], Vec::as_slice)
    }

    /// Every file, keyed by its path in the bundle.
    pub fn files(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.files
    }

    /// The verified Ed25519 signature attached to this bundle, if it is signed.
    pub fn signature(&self) -> Option<&BundleSignature> {
        self.signature.as_ref()
    }

    /// The public key that signed this bundle, if it is signed.
    pub fn signer(&self) -> Option<PublicKey> {
        self.signature.as_ref().map(BundleSignature::public_key)
    }

    /// Returns a signed copy of this bundle using `key`. The bundle's [`Digest`] is
    /// unchanged.
    pub fn sign(&self, key: &SigningKey) -> Self {
        let mut signed = self.clone();
        signed.signature = Some(BundleSignature::sign(self.digest(), key));
        signed
    }

    /// The file name a bundle of this app should have, e.g. `hello_world-0.1.0.omni`.
    pub fn file_name(&self) -> String {
        format!("{}-{}.omni", self.manifest.name, self.manifest.version)
    }

    fn index_bytes(&self) -> Vec<u8> {
        let index = Index {
            format: FORMAT_VERSION,
            files: self
                .files
                .iter()
                .map(|(path, data)| IndexEntry {
                    path: path.clone(),
                    size: data.len() as u64,
                    blake3: blake3::hash(data).to_hex().to_string(),
                })
                .collect(),
        };
        // Turning these plain structs into JSON can't fail.
        serde_json::to_vec(&index).unwrap_or_default()
    }

    /// The hash that identifies this bundle's contents.
    pub fn digest(&self) -> Digest {
        Digest(blake3::hash(&self.index_bytes()))
    }

    /// The bundle as bytes. The same files (and signature, if any) always give the same
    /// bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        // Writing to a Vec can only fail if a path is too long for tar, and
        // `check_path` has already ruled that out.
        let _ = append(&mut builder, INDEX_PATH, &self.index_bytes());
        if let Some(sig) = &self.signature {
            let _ = append(&mut builder, SIGNATURE_PATH, &sig.to_json_bytes());
        }
        for (path, data) in &self.files {
            let _ = append(&mut builder, path, data);
        }
        builder.into_inner().unwrap_or_default()
    }

    /// Writes the bundle to `path`.
    pub fn write_to_path(&self, path: impl AsRef<Path>) -> Result<(), BundleError> {
        let path = path.as_ref();
        fs::write(path, self.to_bytes()).map_err(|source| BundleError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Reads and checks a bundle, including its signature if present.
    pub fn read(input: impl Read) -> Result<Self, BundleError> {
        let mut archive = tar::Archive::new(input);
        let mut entries = archive.entries().map_err(invalid)?;

        let mut first = entries
            .next()
            .ok_or_else(|| invalid("the archive is empty"))?
            .map_err(invalid)?;
        if entry_path(&first)? != INDEX_PATH {
            return Err(invalid(format!("the first file must be {INDEX_PATH}")));
        }
        let raw_index = read_entry(&mut first)?;
        let index: Index = serde_json::from_slice(&raw_index)
            .map_err(|e| invalid(format!("{INDEX_PATH} can't be read: {e}")))?;
        if index.format != FORMAT_VERSION {
            return Err(invalid(format!(
                "it uses format {}, but this omnirt reads format {FORMAT_VERSION}",
                index.format
            )));
        }
        let mut expected: BTreeMap<String, IndexEntry> = index
            .files
            .into_iter()
            .map(|entry| (entry.path.clone(), entry))
            .collect();

        let mut signature = None;
        let mut files = BTreeMap::new();
        for (idx, entry) in entries.enumerate() {
            let mut entry = entry.map_err(invalid)?;
            let path = entry_path(&entry)?;
            if path == SIGNATURE_PATH {
                if idx != 0 || signature.is_some() {
                    return Err(invalid(format!(
                        "{SIGNATURE_PATH} must appear at most once, right after {INDEX_PATH}"
                    )));
                }
                let data = read_entry(&mut entry)?;
                let sig = BundleSignature::from_json_bytes(&data)?;
                signature = Some(sig);
                continue;
            }
            // Removing it means a second copy of the same path is refused too.
            let listed = expected.remove(&path).ok_or_else(|| {
                invalid(format!(
                    "`{path}` is not listed in the index, or appears twice"
                ))
            })?;
            let data = read_entry(&mut entry)?;
            if data.len() as u64 != listed.size
                || blake3::hash(&data).to_hex().as_str() != listed.blake3
            {
                return Err(BundleError::HashMismatch(path));
            }
            files.insert(path, data);
        }
        if let Some(path) = expected.keys().next() {
            return Err(invalid(format!(
                "`{path}` is listed in the index but missing"
            )));
        }
        // Checks the paths, the total size and the manifest.
        let mut bundle = Self::from_files(files)?;
        if let Some(sig) = &signature {
            sig.verify(bundle.digest())?;
        }
        bundle.signature = signature;
        Ok(bundle)
    }

    /// Reads and checks the bundle at `path`.
    pub fn read_path(path: impl AsRef<Path>) -> Result<Self, BundleError> {
        let path = path.as_ref();
        let file = fs::File::open(path).map_err(|source| BundleError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Self::read(io::BufReader::new(file))
    }

    /// Unpacks every file into `dir`, which is created if needed. Existing files are never
    /// overwritten: unpacking fails instead.
    pub fn extract_to(&self, dir: impl AsRef<Path>) -> Result<(), BundleError> {
        for (path, data) in &self.files {
            // `check_path` has ruled out absolute paths and `..`, so this stays in `dir`.
            let target = dir.as_ref().join(path);
            let io = |source| BundleError::Io {
                path: target.clone(),
                source,
            };
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(io)?;
            }
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .and_then(|mut file| file.write_all(data))
                .map_err(io)?;
        }
        Ok(())
    }
}

fn file_error(path: &Path, source: io::Error) -> BundleError {
    BundleError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn read_app_file(path: &Path, size: u64, total: &mut u64) -> Result<Vec<u8>, BundleError> {
    let remaining = MAX_BUNDLE_BYTES - *total;
    let too_large = || {
        invalid(format!(
            "including {} exceeds the {MAX_BUNDLE_BYTES}-byte bundle limit",
            path.display()
        ))
    };
    if size > remaining {
        return Err(too_large());
    }
    let file = fs::File::open(path).map_err(|source| file_error(path, source))?;
    let mut bytes = Vec::new();
    // A file can grow between checking its size and reading it.
    file.take(remaining + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| file_error(path, source))?;
    if bytes.len() as u64 > remaining {
        return Err(too_large());
    }
    *total += bytes.len() as u64;
    Ok(bytes)
}

fn folder_file_type(path: &Path, metadata: &fs::Metadata) -> Result<fs::FileType, BundleError> {
    let kind = metadata.file_type();
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        // FILE_ATTRIBUTE_REPARSE_POINT covers junctions and other reparse points.
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(invalid(format!(
                "{} is a link or reparse point",
                path.display()
            )));
        }
    }
    if !kind.is_file() && !kind.is_dir() {
        return Err(invalid(format!(
            "{} must be a regular file or directory without links",
            path.display()
        )));
    }
    Ok(kind)
}

fn collect_folder(
    app: &Path,
    folder: &str,
    files: &mut BTreeMap<String, Vec<u8>>,
    total: &mut u64,
) -> Result<(), BundleError> {
    let root = app.join(folder);
    let metadata = match fs::symlink_metadata(&root) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(source) => return Err(file_error(&root, source)),
    };
    if !folder_file_type(&root, &metadata)?.is_dir() {
        return Err(invalid(format!("{} must be a directory", root.display())));
    }

    let mut pending = vec![(root, folder.to_owned())];
    while let Some((dir, prefix)) = pending.pop() {
        let entries = fs::read_dir(&dir).map_err(|source| file_error(&dir, source))?;
        for entry in entries {
            let entry = entry.map_err(|source| file_error(&dir, source))?;
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_str().filter(|name| !name.contains(['\\', ':']));
            let name = name.ok_or_else(|| invalid(format!("invalid bundle filename: {path:?}")))?;
            let bundle_path = format!("{prefix}/{name}");
            let metadata =
                fs::symlink_metadata(&path).map_err(|source| file_error(&path, source))?;
            if folder_file_type(&path, &metadata)?.is_dir() {
                pending.push((path, bundle_path));
            } else {
                check_path(&bundle_path)?;
                let bytes = read_app_file(&path, metadata.len(), total)?;
                files.insert(bundle_path, bytes);
            }
        }
    }
    Ok(())
}

/// Paths must stay inside the bundle and fit the USTAR header used to write it.
fn check_path(path: &str) -> Result<(), BundleError> {
    let bad = path.is_empty()
        || path.len() > 255
        || path == INDEX_PATH
        || path == SIGNATURE_PATH
        || path.starts_with('/')
        || path.contains(['\\', ':', '\0'])
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..");
    if bad {
        Err(invalid(format!("the path `{path}` is not allowed")))
    } else {
        tar::Header::new_ustar().set_path(path).map_err(|error| {
            invalid(format!(
                "the path `{path}` cannot fit in a USTAR header: {error}"
            ))
        })
    }
}

/// The path of a tar entry. Only regular files are allowed: no links or folders.
fn entry_path<R: Read>(entry: &tar::Entry<'_, R>) -> Result<String, BundleError> {
    let raw = entry.path_bytes();
    let path = String::from_utf8_lossy(&raw).into_owned();
    if entry.header().entry_type() != tar::EntryType::Regular {
        return Err(invalid(format!("`{path}` is not a regular file")));
    }
    Ok(path)
}

/// Reads one entry, refusing anything too big before reading it.
fn read_entry<R: Read>(entry: &mut tar::Entry<'_, R>) -> Result<Vec<u8>, BundleError> {
    let size = entry.header().size().map_err(invalid)?;
    if size > MAX_BUNDLE_BYTES {
        return Err(invalid(format!("a file is {size} bytes, which is too big")));
    }
    let mut data = Vec::new();
    entry.read_to_end(&mut data).map_err(invalid)?;
    Ok(data)
}

/// Appends a file with a header that doesn't depend on who packed it, or when.
fn append<W: Write>(builder: &mut tar::Builder<W>, path: &str, data: &[u8]) -> io::Result<()> {
    let mut header = tar::Header::new_ustar();
    header.set_path(path)?;
    header.set_size(data.len() as u64);
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mode(0o644);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_cksum();
    builder.append(&header, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = "manifest_version = 1\n[app]\nname = \"hello_world\"\nversion = \"0.1.0\"\n[execution]\nentry = \"hello.wasm\"\n";
    /// The smallest valid module. Its contents don't matter to bundles.
    const WASM: &[u8] = b"\0asm\x01\0\0\0";

    fn bundle() -> Bundle {
        Bundle::from_files(BTreeMap::from([
            (MANIFEST_PATH.to_owned(), MANIFEST.as_bytes().to_vec()),
            ("hello.wasm".to_owned(), WASM.to_vec()),
        ]))
        .unwrap()
    }

    /// Builds a tar by hand, to make archives that `Bundle::to_bytes` never would.
    fn raw_tar(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (path, data) in entries {
            let mut header = tar::Header::new_ustar();
            // Set the name directly, so paths `set_path` would refuse can be tested.
            header.as_old_mut().name[..path.len()].copy_from_slice(path.as_bytes());
            header.set_size(data.len() as u64);
            header.set_entry_type(tar::EntryType::Regular);
            header.set_cksum();
            builder.append(&header, *data).unwrap();
        }
        builder.into_inner().unwrap()
    }

    #[test]
    fn packs_the_same_bytes_every_time_and_reads_them_back() {
        let original = bundle();
        assert_eq!(original.to_bytes(), bundle().to_bytes());
        assert_eq!(original.file_name(), "hello_world-0.1.0.omni");
        assert_eq!(original.signer(), None);

        let read = Bundle::read(original.to_bytes().as_slice()).unwrap();
        assert_eq!(read.files(), original.files());
        assert_eq!(read.digest(), original.digest());
        assert_eq!(read.signer(), None);

        let dir = tempfile::tempdir().unwrap();
        read.extract_to(dir.path()).unwrap();
        assert_eq!(
            Bundle::from_dir(dir.path()).unwrap().digest(),
            original.digest()
        );
        assert!(read.extract_to(dir.path()).is_err(), "never overwrites");
    }

    #[test]
    fn signs_and_verifies_a_bundle_preserving_its_digest() {
        let key = SigningKey::generate();
        let unsigned = bundle();
        let signed = unsigned.sign(&key);

        assert_eq!(signed.digest(), unsigned.digest());
        assert_eq!(signed.signer(), Some(key.public_key()));
        assert_eq!(signed.to_bytes(), unsigned.sign(&key).to_bytes());

        let read = Bundle::read(signed.to_bytes().as_slice()).unwrap();
        assert_eq!(read.digest(), unsigned.digest());
        assert_eq!(read.signer(), Some(key.public_key()));
        assert_eq!(read.files(), unsigned.files());
    }

    #[test]
    fn refuses_tampered_file_index_or_signature() {
        let key = SigningKey::generate();
        let other_key = SigningKey::generate();
        let original = bundle();
        let signed = original.sign(&key);
        let index = original.index_bytes();
        let sig_bytes = signed.signature().unwrap().to_json_bytes();

        // 1. Tamper with an app file.
        let mut bad_wasm = WASM.to_vec();
        bad_wasm[0] ^= 0xff;
        let tampered_file = raw_tar(&[
            (INDEX_PATH, index.as_slice()),
            (SIGNATURE_PATH, sig_bytes.as_slice()),
            (MANIFEST_PATH, MANIFEST.as_bytes()),
            ("hello.wasm", bad_wasm.as_slice()),
        ]);
        assert!(matches!(
            Bundle::read(tampered_file.as_slice()),
            Err(BundleError::HashMismatch(_))
        ));

        // 2. Tamper with the index (re-hashed file, old signature).
        let mut modified_bundle_files = original.files().clone();
        modified_bundle_files.insert("hello.wasm".to_owned(), bad_wasm.clone());
        let new_index = Bundle::from_files(modified_bundle_files)
            .unwrap()
            .index_bytes();
        let tampered_index = raw_tar(&[
            (INDEX_PATH, new_index.as_slice()),
            (SIGNATURE_PATH, sig_bytes.as_slice()),
            (MANIFEST_PATH, MANIFEST.as_bytes()),
            ("hello.wasm", bad_wasm.as_slice()),
        ]);
        assert!(matches!(
            Bundle::read(tampered_index.as_slice()),
            Err(BundleError::InvalidSignature(_))
        ));

        // 3. Tamper with a byte in the signature JSON (flip a hex digit).
        let mut bad_sig_str = String::from_utf8(sig_bytes.clone()).unwrap();
        let sig_pos = bad_sig_str.rfind("\"signature\":\"").unwrap() + "\"signature\":\"".len();
        let flipped = if bad_sig_str.as_bytes()[sig_pos] == b'0' {
            "1"
        } else {
            "0"
        };
        bad_sig_str.replace_range(sig_pos..sig_pos + 1, flipped);
        let tampered_sig = raw_tar(&[
            (INDEX_PATH, index.as_slice()),
            (SIGNATURE_PATH, bad_sig_str.as_bytes()),
            (MANIFEST_PATH, MANIFEST.as_bytes()),
            ("hello.wasm", WASM),
        ]);
        assert!(matches!(
            Bundle::read(tampered_sig.as_slice()),
            Err(BundleError::InvalidSignature(_))
        ));

        // 4. Swap public key in signature JSON for another valid key.
        let swapped_sig_str = String::from_utf8(sig_bytes.clone())
            .unwrap()
            .replace(&key.public_key().to_hex(), &other_key.public_key().to_hex());
        let swapped_key = raw_tar(&[
            (INDEX_PATH, index.as_slice()),
            (SIGNATURE_PATH, swapped_sig_str.as_bytes()),
            (MANIFEST_PATH, MANIFEST.as_bytes()),
            ("hello.wasm", WASM),
        ]);
        assert!(matches!(
            Bundle::read(swapped_key.as_slice()),
            Err(BundleError::InvalidSignature(_))
        ));

        // 5. Put signature in the wrong position (after app files).
        let wrong_pos = raw_tar(&[
            (INDEX_PATH, index.as_slice()),
            (MANIFEST_PATH, MANIFEST.as_bytes()),
            ("hello.wasm", WASM),
            (SIGNATURE_PATH, sig_bytes.as_slice()),
        ]);
        assert!(matches!(
            Bundle::read(wrong_pos.as_slice()),
            Err(BundleError::Invalid(_))
        ));
    }

    #[test]
    fn refuses_files_that_are_not_in_the_index() {
        let bytes = bundle().to_bytes();
        let index = Bundle::read(bytes.as_slice()).unwrap().index_bytes();
        let smuggled = raw_tar(&[
            (INDEX_PATH, index.as_slice()),
            (MANIFEST_PATH, MANIFEST.as_bytes()),
            ("hello.wasm", WASM),
            ("extra.wasm", b"surprise"),
        ]);
        let err = Bundle::read(smuggled.as_slice()).unwrap_err();
        assert!(err.to_string().contains("extra.wasm"), "{err}");
    }

    #[test]
    fn refuses_paths_that_leave_the_bundle() {
        for path in [
            "../evil.wasm",
            "/etc/passwd",
            "a/../../evil",
            "a\\b",
            SIGNATURE_PATH,
        ] {
            let mut files = bundle().files().clone();
            files.insert(path.to_owned(), b"x".to_vec());
            assert!(Bundle::from_files(files).is_err(), "{path}");
        }
    }

    #[test]
    fn packs_nested_and_hidden_assets_in_path_order() {
        let dir = tempfile::tempdir().unwrap();
        bundle().extract_to(dir.path()).unwrap();
        fs::create_dir_all(dir.path().join("assets/nested/deep")).unwrap();
        fs::create_dir(dir.path().join("assets/empty")).unwrap();
        fs::write(dir.path().join("assets/nested/deep/words.txt"), b"one two").unwrap();
        fs::write(dir.path().join("assets/.hidden"), b"hidden").unwrap();

        let packed = Bundle::from_dir(dir.path()).unwrap();
        let paths: Vec<_> = packed.files().keys().map(String::as_str).collect();
        assert_eq!(
            paths,
            [
                "app.toml",
                "assets/.hidden",
                "assets/nested/deep/words.txt",
                "hello.wasm"
            ]
        );
        assert_eq!(packed.files()["assets/nested/deep/words.txt"], b"one two");
        assert_eq!(packed.files()["assets/.hidden"], b"hidden");
        let bytes = packed.to_bytes();
        assert_eq!(Bundle::from_dir(dir.path()).unwrap().to_bytes(), bytes);
        let unpacked = Bundle::read(bytes.as_slice()).unwrap();
        assert_eq!(unpacked.files(), packed.files());
        assert_eq!(unpacked.digest(), packed.digest());
    }

    #[test]
    fn packs_an_entry_under_assets_once() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("assets")).unwrap();
        fs::write(
            dir.path().join(MANIFEST_PATH),
            MANIFEST.replace("hello.wasm", "assets/hello.wasm"),
        )
        .unwrap();
        fs::write(dir.path().join("assets/hello.wasm"), WASM).unwrap();

        let packed = Bundle::from_dir(dir.path()).unwrap();
        assert_eq!(packed.files().len(), 2);
        assert_eq!(packed.wasm(), WASM);
    }

    #[test]
    fn refuses_assets_when_it_is_a_file() {
        let dir = tempfile::tempdir().unwrap();
        bundle().extract_to(dir.path()).unwrap();
        fs::write(dir.path().join("assets"), b"file").unwrap();
        let error = Bundle::from_dir(dir.path()).unwrap_err().to_string();
        assert!(error.contains("assets must be a directory"), "{error}");
    }

    #[test]
    fn refuses_paths_that_do_not_fit_ustar() {
        let mut files = bundle().files().clone();
        let path = format!("assets/{}", "a".repeat(101));
        files.insert(path.clone(), vec![]);
        let error = Bundle::from_files(files).unwrap_err().to_string();
        assert!(error.contains(&path) && error.contains("USTAR"), "{error}");
    }

    #[test]
    fn refuses_a_file_that_would_exceed_the_total_size_limit() {
        let dir = tempfile::tempdir().unwrap();
        bundle().extract_to(dir.path()).unwrap();
        fs::create_dir(dir.path().join("assets")).unwrap();
        let path = dir.path().join("assets/large.bin");
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_BUNDLE_BYTES)
            .unwrap();

        // The asset fits by itself, but not alongside the manifest and entry.
        let error = Bundle::from_dir(dir.path()).unwrap_err().to_string();
        assert!(
            error.contains("large.bin") && error.contains("bundle limit"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn refuses_links_at_the_assets_root_and_in_nested_folders() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        bundle().extract_to(dir.path()).unwrap();
        fs::write(target.path().join("words.txt"), b"outside").unwrap();
        let assets = dir.path().join("assets");
        symlink(target.path(), &assets).unwrap();
        let error = Bundle::from_dir(dir.path()).unwrap_err().to_string();
        assert!(
            error.contains("assets") && error.contains("links"),
            "{error}"
        );

        fs::remove_file(&assets).unwrap();
        fs::create_dir_all(assets.join("nested")).unwrap();
        symlink(target.path().join("words.txt"), assets.join("nested/link")).unwrap();
        let error = Bundle::from_dir(dir.path()).unwrap_err().to_string();
        assert!(
            error.contains("nested/link") && error.contains("links"),
            "{error}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn refuses_invalid_asset_names() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let dir = tempfile::tempdir().unwrap();
        bundle().extract_to(dir.path()).unwrap();
        let assets = dir.path().join("assets");
        fs::create_dir(&assets).unwrap();
        for name in [b"bad:name".as_slice(), b"bad\\name", b"bad\xffname"] {
            let file = assets.join(OsStr::from_bytes(name));
            fs::write(&file, b"words").unwrap();
            let error = Bundle::from_dir(dir.path()).unwrap_err().to_string();
            assert!(error.contains(&format!("{file:?}")), "{error}");
            fs::remove_file(file).unwrap();
        }
    }
}

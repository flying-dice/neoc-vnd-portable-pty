//! A path between a Lua string and the operating system: what `program` and `cwd` are.
//!
//! A Lua string is bytes and so is a Unix path, so every path round-trips, UTF-8 or not. (Native modules are not
//! supported on Windows, where a path is text; this module is Unix only, like the library it ships as.)

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use neoc_module::mlua_ir::ir::Ty;
use neoc_module::mlua_ir::{Registry, Shape};

/// A path, or a part of one: a string to a script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsPath(pub PathBuf);

impl OsPath {
    /// The path of an operating-system string.
    pub fn of(text: impl AsRef<OsStr>) -> Self {
        Self(PathBuf::from(text.as_ref()))
    }
}

impl AsRef<Path> for OsPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

/// As a field of the options' defaults: a string, and only a path that is not UTF-8 as its raw bytes (the options
/// derive serializes a record to describe it).
impl serde::Serialize for OsPath {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0.to_str() {
            Some(text) => serializer.serialize_str(text),
            None => serializer.serialize_bytes(self.0.as_os_str().as_bytes()),
        }
    }
}

/// As a field of the options a script gives: a string, whatever its bytes.
impl<'de> serde::Deserialize<'de> for OsPath {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PathVisitor;

        impl serde::de::Visitor<'_> for PathVisitor {
            type Value = OsPath;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a string")
            }

            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<OsPath, E> {
                Ok(OsPath::of(text))
            }

            fn visit_bytes<E: serde::de::Error>(self, bytes: &[u8]) -> Result<OsPath, E> {
                Ok(OsPath::of(OsStr::from_bytes(bytes)))
            }
        }

        deserializer.deserialize_any(PathVisitor)
    }
}

impl Shape for OsPath {
    fn shape(_: &mut Registry) -> Ty {
        Ty::String
    }
}

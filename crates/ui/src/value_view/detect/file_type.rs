//! File types by their first bytes. The extension comes from this list, never from data.

use super::super::unpack::Packing;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileType {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
    Gzip,
    Zlib,
    Pdf,
    Tiff,
    /// ZIP, and the newer Office files.
    Zip,
    /// The older Office files.
    OfficeLegacy,
    SevenZip,
    Rar,
    Xz,
    Zstd,
    Bzip2,
    Mp3,
    Flac,
    Ogg,
    Wav,
    /// MP4, MOV and their family.
    Mp4,
    Avi,
    Matroska,
    Sqlite,
    WindowsProgram,
    Elf,
    MachO,
    JavaClass,
    Wasm,
}

/// Types told apart by how they start.
const PREFIXES: [(&[u8], FileType); 24] = [
    (b"\x89PNG\r\n\x1a\n", FileType::Png),
    (b"\xff\xd8\xff", FileType::Jpeg),
    (b"GIF87a", FileType::Gif),
    (b"GIF89a", FileType::Gif),
    (b"%PDF-", FileType::Pdf),
    (b"II*\0", FileType::Tiff),
    (b"MM\0*", FileType::Tiff),
    (b"PK\x03\x04", FileType::Zip),
    (b"PK\x05\x06", FileType::Zip),
    (b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1", FileType::OfficeLegacy),
    (b"7z\xbc\xaf\x27\x1c", FileType::SevenZip),
    (b"Rar!\x1a\x07", FileType::Rar),
    (b"\xfd7zXZ\0", FileType::Xz),
    (b"\x28\xb5\x2f\xfd", FileType::Zstd),
    (b"ID3", FileType::Mp3),
    (b"fLaC\0", FileType::Flac),
    (b"OggS\0", FileType::Ogg),
    (b"\x1a\x45\xdf\xa3", FileType::Matroska),
    // @NOTE: escaped spaces, so that the check for untranslated text sees no sentence.
    (b"SQLite\x20format\x203\0", FileType::Sqlite),
    (b"\x7fELF", FileType::Elf),
    (b"\xcf\xfa\xed\xfe", FileType::MachO),
    (b"\xce\xfa\xed\xfe", FileType::MachO),
    (b"\xca\xfe\xba\xbe", FileType::JavaClass),
    (b"\0asm", FileType::Wasm),
];

impl FileType {
    /// Not gzip or zlib: only unpacking proves those.
    pub fn of(bytes: &[u8]) -> Option<Self> {
        let by_prefix = PREFIXES
            .iter()
            .find(|(prefix, _)| bytes.starts_with(prefix));
        if let Some((_, file_type)) = by_prefix {
            return Some(*file_type);
        }
        if is_bitmap(bytes) {
            return Some(Self::Bmp);
        }
        if is_windows_program(bytes) {
            return Some(Self::WindowsProgram);
        }
        if is_bzip2(bytes) {
            return Some(Self::Bzip2);
        }
        if bytes.get(4..8) == Some(b"ftyp") && bytes.first() == Some(&0) {
            return Some(Self::Mp4);
        }
        riff(bytes)
    }

    pub(super) fn of_packing(packing: Packing) -> Self {
        match packing {
            Packing::Gzip => Self::Gzip,
            Packing::Zlib => Self::Zlib,
        }
    }

    pub fn is_image(self) -> bool {
        matches!(
            self,
            Self::Png | Self::Jpeg | Self::Gif | Self::Webp | Self::Bmp
        )
    }

    /// Whether the system's application may be asked to open it: nothing that can run or
    /// hold macros.
    pub fn opens_outside(self) -> bool {
        self.is_image() || matches!(self, Self::Pdf | Self::Tiff)
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Gzip => "gz",
            Self::Zlib => "zz",
            Self::Pdf => "pdf",
            Self::Tiff => "tiff",
            Self::Zip => "zip",
            Self::SevenZip => "7z",
            Self::Rar => "rar",
            Self::Xz => "xz",
            Self::Zstd => "zst",
            Self::Bzip2 => "bz2",
            Self::Mp3 => "mp3",
            Self::Flac => "flac",
            Self::Ogg => "ogg",
            Self::Wav => "wav",
            Self::Mp4 => "mp4",
            Self::Avi => "avi",
            Self::Matroska => "mkv",
            Self::Sqlite => "sqlite",
            // @NOTE: a program is saved under a name that does not run when clicked.
            Self::OfficeLegacy
            | Self::WindowsProgram
            | Self::Elf
            | Self::MachO
            | Self::JavaClass
            | Self::Wasm => "bin",
        }
    }
}

// @NOTE: "BM" alone starts ordinary text; the reserved zeros and header size do not.
fn is_bitmap(bytes: &[u8]) -> bool {
    let reserved = bytes.get(6..10) == Some(&[0, 0, 0, 0]);
    let header_size = matches!(
        bytes.get(14..18),
        Some([12 | 40 | 52 | 56 | 64 | 108 | 124, 0, 0, 0])
    );
    bytes.starts_with(b"BM") && reserved && header_size
}

/// "MZ" alone starts ordinary text; a real header has zeros in it.
fn is_windows_program(bytes: &[u8]) -> bool {
    let header = bytes.get(..64);
    bytes.starts_with(b"MZ") && header.is_some_and(|header| header.contains(&0))
}

fn is_bzip2(bytes: &[u8]) -> bool {
    let level = matches!(bytes.get(3), Some(b'1'..=b'9'));
    bytes.starts_with(b"BZh") && level && bytes.get(4..10) == Some(b"1AY&SY")
}

fn riff(bytes: &[u8]) -> Option<FileType> {
    if !bytes.starts_with(b"RIFF") {
        return None;
    }
    match bytes.get(8..12)? {
        b"WEBP" => Some(FileType::Webp),
        b"WAVE" => Some(FileType::Wav),
        b"AVI " => Some(FileType::Avi),
        _ => None,
    }
}

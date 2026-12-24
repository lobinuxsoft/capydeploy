/// A chunk of file data for transfer.
#[derive(Debug, Clone)]
pub struct Chunk {
    /// Byte offset within the file.
    pub offset: i64,
    /// Size of this chunk in bytes.
    pub size: usize,
    /// Raw chunk data.
    pub data: Vec<u8>,
    /// Relative file path within the upload.
    pub file_path: String,
    /// SHA-256 hex checksum of `data` (empty means no verification).
    pub checksum: String,
}

//! gzip and zlib, stopped by the output limit while reading.

use std::io::Read as _;

use flate2::read::MultiGzDecoder;
use flate2::{Decompress, FlushDecompress, Status};

use super::{Limits, Stop};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Packing {
    Gzip,
    Zlib,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnpackError {
    /// Cut, or not really packed: it does not unpack to the end.
    Damaged,
    TooLarge,
    Stopped,
}

/// What the first bytes say. Only unpacking to the end proves it.
pub fn packing(bytes: &[u8]) -> Option<Packing> {
    match bytes {
        [0x1F, 0x8B, 0x08, ..] => Some(Packing::Gzip),
        [method, flags, ..] if is_zlib_header(*method, *flags) => Some(Packing::Zlib),
        _ => None,
    }
}

/// Deflate, a window of 32 KB at most, a valid check and no preset dictionary.
fn is_zlib_header(method: u8, flags: u8) -> bool {
    let deflate = method & 0x0F == 8 && method >> 4 <= 7;
    let checked = (u16::from(method) * 256 + u16::from(flags)) % 31 == 0;
    deflate && checked && flags & 0x20 == 0
}

pub fn unpack(
    bytes: &[u8],
    packing: Packing,
    limits: &Limits,
    stop: Stop,
) -> Result<Vec<u8>, UnpackError> {
    match packing {
        Packing::Gzip => gunzip(bytes, limits, stop),
        Packing::Zlib => inflate(bytes, limits, stop),
    }
}

/// The size of one read or write while unpacking.
fn chunk_size(limits: &Limits) -> usize {
    limits.stop_check_bytes.max(1)
}

fn gunzip(bytes: &[u8], limits: &Limits, stop: Stop) -> Result<Vec<u8>, UnpackError> {
    let mut decoder = MultiGzDecoder::new(bytes);
    let mut chunk = vec![0; chunk_size(limits)];
    let mut output = Vec::new();
    loop {
        if stop() {
            return Err(UnpackError::Stopped);
        }
        let read = decoder.read(&mut chunk).map_err(|_| UnpackError::Damaged)?;
        if read == 0 {
            return Ok(output);
        }
        if read > limits.output_bytes - output.len() {
            return Err(UnpackError::TooLarge);
        }
        output.extend_from_slice(&chunk[..read]);
    }
}

// @NOTE: the streaming reader takes a cut zlib stream as ended; only the status tells.
fn inflate(bytes: &[u8], limits: &Limits, stop: Stop) -> Result<Vec<u8>, UnpackError> {
    let mut decompress = Decompress::new(true);
    let mut chunk = vec![0; chunk_size(limits)];
    let mut output = Vec::new();
    loop {
        if stop() {
            return Err(UnpackError::Stopped);
        }
        let consumed_before = decompress.total_in();
        let written_before = decompress.total_out();
        let consumed = usize::try_from(consumed_before).map_err(|_| UnpackError::Damaged)?;
        let input = bytes.get(consumed..).ok_or(UnpackError::Damaged)?;
        let status = decompress
            .decompress(input, &mut chunk, FlushDecompress::None)
            .map_err(|_| UnpackError::Damaged)?;
        let written = usize::try_from(decompress.total_out() - written_before)
            .map_err(|_| UnpackError::TooLarge)?;
        if written > limits.output_bytes - output.len() {
            return Err(UnpackError::TooLarge);
        }
        output.extend_from_slice(&chunk[..written]);
        if status == Status::StreamEnd {
            // @NOTE: bytes after the end would be dropped from what is shown.
            let all_read = decompress.total_in() == bytes.len() as u64;
            return all_read.then_some(output).ok_or(UnpackError::Damaged);
        }
        if written == 0 && decompress.total_in() == consumed_before {
            return Err(UnpackError::Damaged);
        }
    }
}

use super::super::Limits;
use super::super::unpack::{Packing, UnpackError, packing, unpack};
use super::samples::{gzip, zlib};
use super::{limits, never};

fn packed() -> [(Vec<u8>, Packing); 2] {
    let text = b"the same words, the same words, the same words";
    [(gzip(text), Packing::Gzip), (zlib(text), Packing::Zlib)]
}

#[test]
fn unpacks_to_the_end() {
    for (bytes, kind) in packed() {
        assert_eq!(packing(&bytes), Some(kind));
        let content = unpack(&bytes, kind, &limits(), &never).unwrap();
        assert!(content.starts_with(b"the same words"));
    }
}

#[test]
fn every_cut_of_a_stream_is_damaged() {
    for (bytes, kind) in packed() {
        for length in 0..bytes.len() {
            let found = unpack(&bytes[..length], kind, &limits(), &never);
            assert_eq!(found, Err(UnpackError::Damaged), "{kind:?} at {length}");
        }
    }
}

#[test]
fn bytes_after_the_end_are_damage() {
    for (mut bytes, kind) in packed() {
        bytes.extend_from_slice(b"tail");
        let found = unpack(&bytes, kind, &limits(), &never);
        assert_eq!(found, Err(UnpackError::Damaged), "{kind:?}");
    }
}

#[test]
fn a_bomb_stops_at_the_output_limit() {
    let zeros = vec![0; 64 * 1024 * 1024];
    let small = Limits {
        output_bytes: 1024 * 1024,
        ..limits()
    };
    for (bytes, kind) in [(gzip(&zeros), Packing::Gzip), (zlib(&zeros), Packing::Zlib)] {
        let found = unpack(&bytes, kind, &small, &never);
        assert_eq!(found, Err(UnpackError::TooLarge), "{kind:?}");
    }
}

// @NOTE: a stack overflow cannot be caught, so reading member after member must not recurse.
#[test]
fn a_long_run_of_empty_members_does_not_grow_the_stack() {
    let bytes = gzip(b"").repeat(200_000);
    let found = unpack(&bytes, Packing::Gzip, &limits(), &never);
    assert_eq!(found, Ok(Vec::new()));
}

#[test]
fn stops_when_asked() {
    for (bytes, kind) in packed() {
        let found = unpack(&bytes, kind, &limits(), &|| true);
        assert_eq!(found, Err(UnpackError::Stopped));
    }
}

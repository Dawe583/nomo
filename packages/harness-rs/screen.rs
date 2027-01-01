//! One-sided prefilter for harness retrieval. A missing four-code-unit
//! sequence proves absence. A collision never proves a match: the caller
//! still checks each candidate against the original fields.
#![cfg_attr(target_arch = "wasm32", no_std)]
#![deny(unsafe_op_in_unsafe_fn)]

use core::sync::atomic::{AtomicU32, Ordering};

// One fresh, private 8 KiB table per corpus. No text or references retained.
static BITS: [AtomicU32; 2048] = [const { AtomicU32::new(0) }; 2048];

fn slot(a: u32, b: u32, c: u32, d: u32) -> (&'static AtomicU32, u32) {
    let lo = a | (b << 16);
    let hi = c | (d << 16);
    let hash = lo.wrapping_mul(0x9e37_79b1) ^ hi.wrapping_mul(0x85eb_ca77);
    let index = (hash >> 16) as usize;
    (&BITS[index / 32], 1 << (index % 32))
}

#[cfg_attr(target_arch = "wasm32", no_mangle)]
pub extern "C" fn add(a: u32, b: u32, c: u32, d: u32) {
    let (word, mask) = slot(a, b, c, d);
    word.fetch_or(mask, Ordering::Relaxed);
}

#[cfg_attr(target_arch = "wasm32", no_mangle)]
pub extern "C" fn possible(a: u32, b: u32, c: u32, d: u32) -> bool {
    let (word, mask) = slot(a, b, c, d);
    word.load(Ordering::Relaxed) & mask != 0
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

#[test]
fn inserted_windows_survive_collisions_and_repetition() {
    assert!(!possible(1, 2, 3, 4));
    for first in 0..=u16::MAX {
        add(first.into(), 0xd83d, 0xdfe0, 0xffff);
        add(first.into(), 0xd83d, 0xdfe0, 0xffff);
    }
    for first in 0..=u16::MAX {
        assert!(possible(first.into(), 0xd83d, 0xdfe0, 0xffff));
    }
}

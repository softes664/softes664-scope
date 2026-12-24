// SPDX-FileCopyrightText: 2026 Konstantin Tarandevich
// SPDX-License-Identifier: Apache-2.0
// softes664-scope: capture and visualization tool of softes664
//! The bytes of a port's pcap stream as tcpdump wrote them: a `Read` between the pipe's buffer and
//! the pcap reader that keeps what passes, for tcpdump's own pcap beside the capture file.

use std::cell::RefCell;
use std::io::{self, Read};
use std::rc::Rc;

/// Passes the bytes of `inner` on and, when it keeps, a copy of them to its [`Kept`].
pub(super) struct Keep<R> {
    inner: R,
    kept: Option<Rc<RefCell<Vec<u8>>>>,
}

/// The bytes a [`Keep`] has passed on since they were last taken.
pub(super) struct Kept(Option<Rc<RefCell<Vec<u8>>>>);

/// A reader of `inner` that keeps what it reads when `on`, and the handle that takes those bytes
/// (always none when not `on`).
pub(super) fn keep<R: Read>(inner: R, on: bool) -> (Keep<R>, Kept) {
    let kept = on.then(|| Rc::new(RefCell::new(Vec::new())));
    let handle = Kept(kept.clone());
    (Keep { inner, kept }, handle)
}

impl<R: Read> Read for Keep<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if let Some(kept) = &self.kept {
            kept.borrow_mut().extend_from_slice(&buf[..n]);
        }
        Ok(n)
    }
}

impl Kept {
    /// The bytes passed on since the last time, in order; empty when nothing is kept.
    pub fn take(&self) -> Vec<u8> {
        self.0
            .as_ref()
            .map_or_else(Vec::new, |kept| std::mem::take(&mut *kept.borrow_mut()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_passes_is_taken_once_and_in_order() {
        let (mut r, kept) = keep(&b"abcdef"[..], true);
        let mut buf = [0; 4];
        r.read_exact(&mut buf).unwrap();
        assert_eq!(kept.take(), b"abcd");
        assert_eq!(kept.take(), b"");
        let mut rest = Vec::new();
        r.read_to_end(&mut rest).unwrap();
        assert_eq!(
            (rest.as_slice(), kept.take().as_slice()),
            (&b"ef"[..], &b"ef"[..])
        );
    }

    #[test]
    fn nothing_is_kept_when_off() {
        let (mut r, kept) = keep(&b"abc"[..], false);
        let mut all = Vec::new();
        r.read_to_end(&mut all).unwrap();
        assert_eq!((all.as_slice(), kept.take()), (&b"abc"[..], Vec::new()));
    }
}

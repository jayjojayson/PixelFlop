//! Pixelspeicher, der bei Bedarf auf die Festplatte ausweicht.
//!
//! `Buf` benimmt sich wie ein Vektor fester Länge. Kleine Puffer liegen immer im Arbeitsspeicher. Sobald die
//! großen zusammen mehr belegen als erlaubt, kommen neue in namenlose Dateien, von denen das Betriebssystem
//! nur die benutzten Teile vorhält.

use bytemuck::Pod;
use pixelflop_sys::swap::Map;
use rayon::prelude::*;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::sync::RwLock;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Ab dieser Größe in Bytes zählt ein Puffer mit und darf ausgelagert werden.
const BIG: usize = 4 << 20;

/// Belegt durch große Puffer, im Arbeitsspeicher und auf der Festplatte.
static RAM: AtomicUsize = AtomicUsize::new(0);
static DISK: AtomicUsize = AtomicUsize::new(0);
static LIMIT: AtomicUsize = AtomicUsize::new(usize::MAX);
static DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Setzt, wie viel Arbeitsspeicher große Puffer belegen dürfen, und wohin der Rest kommt.
pub fn setup(limit: usize, dir: Option<PathBuf>) {
    LIMIT.store(limit, Relaxed);
    if let Ok(mut d) = DIR.write() {
        *d = dir;
    }
}
/// Belegter Platz großer Puffer in Bytes: Arbeitsspeicher und Festplatte.
pub fn used() -> [usize; 2] {
    [RAM.load(Relaxed), DISK.load(Relaxed)]
}
/// Ordner für Auslagerungsdateien.
pub fn dir() -> PathBuf {
    DIR.read().ok().and_then(|d| d.clone()).filter(|d| d.is_dir()).unwrap_or_else(std::env::temp_dir)
}

enum Place<T> {
    Ram(Vec<T>),
    Disk(Map),
}
/// Puffer fester Länge, im Arbeitsspeicher oder auf der Festplatte.
pub struct Buf<T: Pod>(Place<T>);

impl<T: Pod> Buf<T> {
    pub fn zeroed(n: usize) -> Self {
        Self::disk(n).unwrap_or_else(|| Self::ram(vec![T::zeroed(); n]))
    }
    /// Platz auf der Festplatte, wenn der Arbeitsspeicher dafür nicht mehr vorgesehen ist.
    fn disk(n: usize) -> Option<Self> {
        let bytes = n * size_of::<T>();
        if bytes < BIG || RAM.load(Relaxed).saturating_add(bytes) <= LIMIT.load(Relaxed) {
            return None;
        }
        // Reicht der Platz dort nicht, muss es doch der Arbeitsspeicher sein.
        let m = Map::new(&dir(), bytes).ok()?;
        DISK.fetch_add(bytes, Relaxed);
        Some(Self(Place::Disk(m)))
    }
    fn ram(v: Vec<T>) -> Self {
        let n = size_of_val(v.as_slice());
        if n >= BIG {
            RAM.fetch_add(n, Relaxed);
        }
        Self(Place::Ram(v))
    }
    /// Liegt der Inhalt auf der Festplatte?
    pub fn swapped(&self) -> bool {
        matches!(self.0, Place::Disk(_))
    }
}
impl<T: Pod> Drop for Buf<T> {
    fn drop(&mut self) {
        match &self.0 {
            Place::Ram(v) if size_of_val(v.as_slice()) >= BIG => _ = RAM.fetch_sub(size_of_val(v.as_slice()), Relaxed),
            Place::Ram(_) => {}
            Place::Disk(m) => _ = DISK.fetch_sub(m.len(), Relaxed),
        }
    }
}
impl<T: Pod> Deref for Buf<T> {
    type Target = [T];
    #[inline]
    fn deref(&self) -> &[T] {
        match &self.0 {
            Place::Ram(v) => v,
            Place::Disk(m) => bytemuck::cast_slice(m),
        }
    }
}
impl<T: Pod> DerefMut for Buf<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        match &mut self.0 {
            Place::Ram(v) => v,
            Place::Disk(m) => bytemuck::cast_slice_mut(m),
        }
    }
}
/// Kopiert große Bereiche auf allen Kernen.
fn copy<T: Pod + Send + Sync>(to: &mut [T], from: &[T]) {
    const N: usize = 1 << 20;
    to.par_chunks_mut(N).zip(from.par_chunks(N)).for_each(|(a, b)| a.copy_from_slice(b));
}
impl<T: Pod + Send + Sync> Clone for Buf<T> {
    fn clone(&self) -> Self {
        if size_of_val::<[T]>(self) < BIG {
            return Self::ram(self.to_vec());
        }
        let mut b = Self::zeroed(self.len());
        copy(&mut b, self);
        b
    }
}
impl<T: Pod + Send + Sync> From<Vec<T>> for Buf<T> {
    fn from(v: Vec<T>) -> Self {
        match Self::disk(v.len()) {
            Some(mut b) => {
                copy(&mut b, &v);
                b
            }
            None => Self::ram(v),
        }
    }
}
impl<T: Pod + Send + Sync> FromIterator<T> for Buf<T> {
    fn from_iter<I: IntoIterator<Item = T>>(i: I) -> Self {
        i.into_iter().collect::<Vec<T>>().into()
    }
}
impl<T: Pod + Send + Sync> FromParallelIterator<T> for Buf<T> {
    fn from_par_iter<I: IntoParallelIterator<Item = T>>(i: I) -> Self {
        i.into_par_iter().collect::<Vec<T>>().into()
    }
}
impl<T: Pod> Default for Buf<T> {
    fn default() -> Self {
        Self(Place::Ram(vec![]))
    }
}
impl<T: Pod + PartialEq> PartialEq for Buf<T> {
    fn eq(&self, o: &Self) -> bool {
        self.len() == o.len() && (std::ptr::eq(self.as_ptr(), o.as_ptr()) || self[..] == o[..])
    }
}
impl<T: Pod + Eq> Eq for Buf<T> {}
impl<T: Pod> fmt::Debug for Buf<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Buf({}{})", self.len(), if self.swapped() { ", ausgelagert" } else { "" })
    }
}
impl<'a, T: Pod> IntoIterator for &'a Buf<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<T: Pod> AsRef<[T]> for Buf<T> {
    fn as_ref(&self) -> &[T] {
        self
    }
}

#[cfg(test)]
pub(crate) static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn big_buffers_move_to_disk_when_memory_runs_out() {
        let _g = ALONE.lock();
        let n = BIG / 4;
        let small = Buf::<f32>::zeroed(100);
        setup(0, None);
        let mut a = Buf::<f32>::zeroed(n);
        assert!(a.swapped() && !small.swapped() && a.iter().all(|v| *v == 0.0));
        a[n - 1] = 2.5;
        let b = a.clone();
        assert!(b.swapped() && b == a && used()[1] >= 2 * BIG);
        let c: Buf<f32> = a.to_vec().into();
        assert!(c.swapped() && c == a);
        setup(usize::MAX, None);
        let d = c.clone();
        assert!(!d.swapped() && d == c && d[n - 1] == 2.5);
    }
}

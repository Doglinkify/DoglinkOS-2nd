/// Bitmap and reference-count storage used by physical page-frame allocators.
///
/// A set bitmap bit denotes a free physical page.  Callers choose the index
/// space (currently physical page number) and must keep non-RAM holes clear.
pub struct PageMan(pub &'static mut [usize], &'static mut [u8]);

#[allow(clippy::len_without_is_empty)]
impl PageMan {
    pub fn calc_size(len: u64) -> (u64, u64, u64) {
        let bitmap_words = len.div_ceil(usize::BITS as u64);
        (
            bitmap_words,
            len,
            bitmap_words * core::mem::size_of::<usize>() as u64 + len,
        )
    }

    pub fn new(bmp: &'static mut [usize], refcnt: &'static mut [u8]) -> Self {
        bmp.fill(0);
        refcnt.fill(0);
        Self(bmp, refcnt)
    }

    pub fn len(&self) -> usize {
        self.1.len()
    }

    pub fn set(&mut self, pos: usize, value: bool) {
        let word = pos / usize::BITS as usize;
        let bit = pos % usize::BITS as usize;
        let mask = 1_usize << bit;
        if value {
            self.0[word] |= mask;
        } else {
            self.0[word] &= !mask;
        }
    }

    pub fn get(&self, pos: usize) -> bool {
        let word = pos / usize::BITS as usize;
        let bit = pos % usize::BITS as usize;
        self.0[word] & (1_usize << bit) != 0
    }

    pub fn set_range(&mut self, start: usize, end: usize, value: bool) {
        assert!(
            start <= end && end <= self.len(),
            "PageMan range outside bitmap"
        );
        for pos in start..end {
            self.set(pos, value);
        }
    }

    pub fn incref(&mut self, pos: usize) {
        self.1[pos] += 1;
    }

    pub fn decref(&mut self, pos: usize) {
        self.1[pos] -= 1;
    }

    pub fn getref(&self, pos: usize) -> u8 {
        self.1[pos]
    }
}

#[derive(Clone)]
pub(crate) struct BlockBuffer<const SIZE: usize> {
    pending: [u8; SIZE],
    filled: usize,
}

impl<const SIZE: usize> BlockBuffer<SIZE> {
    pub(crate) fn new() -> BlockBuffer<SIZE> {
        BlockBuffer { pending: [0; SIZE], filled: 0 }
    }

    pub(crate) fn absorb(&mut self, data: &[u8], mut process_block: impl FnMut(&[u8])) {
        let mut rest = data;
        if self.filled > 0 {
            let take = (SIZE - self.filled).min(rest.len());
            self.pending[self.filled..self.filled + take].copy_from_slice(&rest[..take]);
            self.filled += take;
            rest = &rest[take..];
            if self.filled < SIZE {
                return;
            }
            process_block(&self.pending);
            self.filled = 0;
        }
        while rest.len() >= SIZE {
            process_block(&rest[..SIZE]);
            rest = &rest[SIZE..];
        }
        self.pending[..rest.len()].copy_from_slice(rest);
        self.filled = rest.len();
    }

    pub(crate) fn pending(&self) -> &[u8] {
        &self.pending[..self.filled]
    }
}

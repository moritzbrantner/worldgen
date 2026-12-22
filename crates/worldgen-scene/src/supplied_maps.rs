//! Kits whose KTX2 maps are all supplied decoded, as the page's workers supply them
//! (`apps/web-three/src/render/kitFiles.ts`), and whose map files cannot be read: a layer that
//! transcodes a map itself, on the page's main thread, fails to load.

use std::{borrow::Cow, cell::RefCell};

use render_engine_kits::{
    Error, Files,
    texture::{Decoded, Encoding},
};

pub(crate) struct SuppliedMaps<F> {
    pub files: F,
    /// The maps taken, and in what encoding.
    pub taken: RefCell<Vec<(String, Encoding)>>,
}

impl<F> SuppliedMaps<F> {
    pub fn new(files: F) -> Self {
        Self {
            files,
            taken: RefCell::default(),
        }
    }
}

impl<F: Files> Files for SuppliedMaps<F> {
    fn read(&self, path: &str) -> Result<Cow<'_, [u8]>, Error> {
        assert!(
            !path.ends_with(".ktx2"),
            "{path} was supplied decoded, yet read: take it with Kit::texture_data"
        );
        self.files.read(path)
    }

    /// A blank map of the file's size with every mip.
    fn decoded(&self, path: &str, encoding: Encoding) -> Option<Decoded> {
        if !path.ends_with(".ktx2") {
            return None;
        }
        let file = self.files.read(path).ok()?;
        // The KTX2 header's `pixelWidth` and `pixelHeight`.
        let size = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
        let (width, height) = (size(20), size(24));
        let bytes: u32 = (0..=width.max(height).ilog2())
            .map(|mip| ((width >> mip).max(1), (height >> mip).max(1)))
            .map(|(w, h)| match encoding {
                Encoding::Rgba8 => w * h * 4,
                Encoding::Bc7 => w.div_ceil(4) * h.div_ceil(4) * 16,
            })
            .sum();
        self.taken.borrow_mut().push((path.to_owned(), encoding));
        let map = Decoded::from_bytes(width, height, encoding, &vec![128; bytes as usize]);
        Some(map.expect("whole levels"))
    }
}

/// A KTX2 file's header for a `side`² map: all of it [`SuppliedMaps`] reads.
pub(crate) fn header(side: u32) -> Vec<u8> {
    let mut bytes = vec![0; 80];
    bytes[20..24].copy_from_slice(&side.to_le_bytes());
    bytes[24..28].copy_from_slice(&side.to_le_bytes());
    bytes
}

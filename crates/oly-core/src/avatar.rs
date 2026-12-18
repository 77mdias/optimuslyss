//! Avatar upload: decode with limits, crop, resize to 256, lossless WebP
//! without metadata, then give the decode memory back (plan D-M2-8, §9).
//! Filled by (b4).

// shortcut: links the dependency the (b4) slice uses; drop it when the code lands.
use image as _;

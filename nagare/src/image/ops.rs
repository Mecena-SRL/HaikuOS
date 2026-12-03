use crate::Image;
pub fn crop(img: &Image, x: u32, y: u32, w: u32, h: u32) -> Image {
    let mut px = alloc::vec::Vec::with_capacity((w * h) as usize);
    for r in y..y + h { px.extend_from_slice(&img.px[(r * img.w + x) as usize..(r * img.w + x + w) as usize]); }
    Image { w, h, px }
}

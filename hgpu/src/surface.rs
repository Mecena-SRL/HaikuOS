//! Viste 2D con stride in elementi. Nessuna allocazione, nessun accesso al
//! padding. La dimensione dell'ultima riga non include padding non utilizzato.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceError {
    Empty,
    Stride,
    Buffer,
    Region,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Rect {
    pub const fn full(width: u16, height: u16) -> Self {
        Self {
            x: 0,
            y: 0,
            w: width,
            h: height,
        }
    }

    pub(crate) fn check(self, width: u16, height: u16) -> Result<(), SurfaceError> {
        if self.w == 0
            || self.h == 0
            || u32::from(self.x) + u32::from(self.w) > u32::from(width)
            || u32::from(self.y) + u32::from(self.h) > u32::from(height)
        {
            return Err(SurfaceError::Region);
        }
        Ok(())
    }
}

fn layout<T>(len: usize, w: u16, h: u16, stride: usize) -> Result<(), SurfaceError> {
    if w == 0 || h == 0 || core::mem::size_of::<T>() == 0 {
        return Err(SurfaceError::Empty);
    }
    let w = usize::from(w);
    if stride < w {
        return Err(SurfaceError::Stride);
    }
    let n = usize::from(h - 1)
        .checked_mul(stride)
        .and_then(|v| v.checked_add(w))
        .ok_or(SurfaceError::Buffer)?;
    if n > len {
        return Err(SurfaceError::Buffer);
    }
    Ok(())
}

pub struct View<'a, T> {
    data: &'a [T],
    w: u16,
    h: u16,
    stride: usize,
}

impl<'a, T> View<'a, T> {
    pub fn new(data: &'a [T], w: u16, h: u16, stride: usize) -> Result<Self, SurfaceError> {
        layout::<T>(data.len(), w, h, stride)?;
        Ok(Self { data, w, h, stride })
    }

    pub const fn dimensions(&self) -> (u16, u16) {
        (self.w, self.h)
    }

    pub fn dense(&self) -> Option<&'a [T]> {
        (self.h == 1 || self.stride == usize::from(self.w))
            .then(|| &self.data[..usize::from(self.w) * usize::from(self.h)])
    }

    pub fn row(&self, y: u16) -> Option<&'a [T]> {
        (y < self.h).then(|| {
            let at = usize::from(y) * self.stride;
            &self.data[at..at + usize::from(self.w)]
        })
    }
}

pub struct ViewMut<'a, T> {
    data: &'a mut [T],
    w: u16,
    h: u16,
    stride: usize,
}

impl<'a, T> ViewMut<'a, T> {
    pub fn new(data: &'a mut [T], w: u16, h: u16, stride: usize) -> Result<Self, SurfaceError> {
        layout::<T>(data.len(), w, h, stride)?;
        Ok(Self { data, w, h, stride })
    }

    pub const fn dimensions(&self) -> (u16, u16) {
        (self.w, self.h)
    }

    pub fn dense_mut(&mut self) -> Option<&mut [T]> {
        (self.h == 1 || self.stride == usize::from(self.w))
            .then(|| &mut self.data[..usize::from(self.w) * usize::from(self.h)])
    }

    pub fn row_mut(&mut self, y: u16) -> Option<&mut [T]> {
        (y < self.h).then(|| {
            let at = usize::from(y) * self.stride;
            &mut self.data[at..at + usize::from(self.w)]
        })
    }
}

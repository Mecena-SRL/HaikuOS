//! Immagini, viste e lettori. Un'immagine sta in memoria come la vuole il motore 3D ([`h3d::immagini`]); profondità e stampo ne hanno una
//! per uno. Una vista e un lettore sono poche parole che i programmi leggono da sé.
use crate::istanza::Dispositivo;
use crate::memoria::{a_parte, richiesta, Buffer, Memoria};
use crate::schermo::Catena;
use crate::vk::*;
use crate::{attaccata, butta, di, fila, nuovo, Ali};
use h3d::formati::{Formato, Numeri};
use h3d::immagini::{come, descrivi, Bordo, Lettura, Misure, COME, DESCRITTA, LETTORE};

/// Un formato: i canali di un pixel, e quanti byte ha per l'app.
#[derive(Clone, Copy)]
pub struct Tessuto {
    pub f: Formato,
    pub byte: u32,
    /// Per l'app la profondità è un intero di tanti bit, 16 o 24; in memoria sta come le altre, un float per pixel. Se no 0.
    pub passi: u8,
}
/// Un float o un intero solo, da 32 bit.
const PROFONDO: Formato = Formato { canali: [(0, 32), (0, 0), (0, 0), (0, 0)], numeri: Numeri::Float };
const STAMPO: Formato = Formato { numeri: Numeri::Uint, ..PROFONDO };

/// Un formato di colori, anche di quelli che servono solo ai vertici.
pub fn colori(n: VkFormat) -> Option<(Tessuto, &'static str)> {
    let &(_, byte, canali, numeri) = FORMATI.iter().find(|f| f.0 == n)?;
    let che = match numeri {
        "UNORM" => Numeri::Unorm,
        "SNORM" => Numeri::Snorm,
        "SRGB" => Numeri::Srgb,
        "UINT" | "USCALED" => Numeri::Uint,
        "SINT" | "SSCALED" => Numeri::Sint,
        "EFLOAT" => Numeri::Condiviso,
        _ => Numeri::Float,
    };
    canali.iter().all(|c| c.1 <= 32).then_some((Tessuto { f: Formato { canali, numeri: che }, byte: byte as u32, passi: 0 }, numeri))
}
/// Di che pezzi è fatta un'immagine di quel formato: a che cosa serve ognuno, e com'è.
pub fn piani(n: VkFormat) -> Vec<(VkImageAspectFlags, Tessuto)> {
    let fondo = |passi| (VK_IMAGE_ASPECT_DEPTH_BIT, Tessuto { f: PROFONDO, byte: if passi == 16 { 2 } else { 4 }, passi });
    let stampo = (VK_IMAGE_ASPECT_STENCIL_BIT, Tessuto { f: STAMPO, byte: 1, passi: 0 });
    match n {
        VK_FORMAT_D16_UNORM => vec![fondo(16)],
        VK_FORMAT_X8_D24_UNORM_PACK32 => vec![fondo(24)],
        VK_FORMAT_D32_SFLOAT => vec![fondo(0)],
        VK_FORMAT_S8_UINT => vec![stampo],
        VK_FORMAT_D16_UNORM_S8_UINT => vec![fondo(16), stampo],
        VK_FORMAT_D24_UNORM_S8_UINT => vec![fondo(24), stampo],
        VK_FORMAT_D32_SFLOAT_S8_UINT => vec![fondo(0), stampo],
        // Zink (Mesa 25) ne scambia i due canali.
        VK_FORMAT_R4G4_UNORM_PACK8 => Vec::new(),
        _ => colori(n).filter(|(t, c)| t.f.caso().is_some() && t.byte.is_power_of_two() && !c.ends_with("SCALED")).map(|(t, _)| (VK_IMAGE_ASPECT_COLOR_BIT, t)).into_iter().collect(),
    }
}

/// Un pezzo di un'immagine.
pub struct Piano {
    pub aspetto: VkImageAspectFlags,
    pub t: Tessuto,
    pub m: Misure,
    /// Da che parola dell'immagine comincia.
    da: u64,
}
pub struct Immagine {
    /// Da che byte comincia, da quando l'app le dà una memoria.
    pub da: u64,
    pub formato: VkFormat,
    pub solida: bool,
    /// Pixel in fila riga per riga, come li vede il processore: quanti byte ha una riga. Si può solo copiare.
    pub righe: Option<u32>,
    pub piani: Vec<Piano>,
    pub lunga: u64,
}
impl Immagine {
    pub fn piano(&self, aspetti: VkImageAspectFlags) -> Option<&Piano> {
        self.piani.iter().find(|p| p.aspetto & aspetti != 0)
    }
    /// Da che parola della memoria comincia un pezzo.
    pub fn inizio(&self, p: &Piano) -> u64 {
        self.da / 4 + p.da
    }
}
pub fn immagine(i: &VkImageCreateInfo) -> Immagine {
    let (e, solida) = (i.extent, i.imageType == VK_IMAGE_TYPE_3D);
    let mut lunga = 0;
    let piani: Vec<_> = piani(i.format)
        .into_iter()
        .map(|(aspetto, t)| {
            let m = Misure { lati: [e.width, e.height, e.depth], livelli: i.mipLevels, strati: i.arrayLayers, campioni: i.samples, parole: t.f.parole() };
            let da = lunga;
            lunga += m.livello(m.livelli);
            Piano { aspetto, t, m, da }
        })
        .collect();
    let righe = (i.tiling == VK_IMAGE_TILING_LINEAR && !piani.is_empty()).then(|| (e.width * piani[0].t.byte).next_multiple_of(64));
    if let Some(r) = righe {
        lunga = (r as u64 * e.height as u64).div_ceil(4);
    }
    Immagine { da: 0, formato: i.format, solida, righe, piani, lunga: lunga * 4 }
}
pub unsafe extern "system" fn vkCreateImage(_: VkDevice, i: *const VkImageCreateInfo, _: Ali, m: *mut VkImage) -> VkResult {
    let v = immagine(&*i);
    if v.piani.is_empty() {
        crate::dire(|| format!("immagine di formato {}", (*i).format));
        return VK_ERROR_FORMAT_NOT_SUPPORTED;
    }
    *m = nuovo(v);
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyImage(_: VkDevice, m: VkImage, _: Ali) {
    butta::<Immagine>(m);
}
/// Un blocco di 8×8 pixel comincia all'inizio di una riga di memoria del processore.
const BLOCCO: u64 = 256;
pub unsafe extern "system" fn vkGetImageMemoryRequirements(_: VkDevice, m: VkImage, r: *mut VkMemoryRequirements) {
    *r = richiesta(di::<Immagine>(m).lunga, BLOCCO);
}
pub unsafe extern "system" fn vkGetImageMemoryRequirements2(d: VkDevice, i: *const VkImageMemoryRequirementsInfo2, r: *mut VkMemoryRequirements2) {
    vkGetImageMemoryRequirements(d, (*i).image, &mut (*r).memoryRequirements);
    a_parte(r);
}
pub unsafe extern "system" fn vkGetDeviceImageMemoryRequirements(_: VkDevice, i: *const VkDeviceImageMemoryRequirements, r: *mut VkMemoryRequirements2) {
    (*r).memoryRequirements = richiesta(immagine(&*(*i).pCreateInfo).lunga, BLOCCO);
    a_parte(r);
}
pub unsafe extern "system" fn vkGetImageSparseMemoryRequirements(_: VkDevice, _: VkImage, n: *mut u32, _: *mut VkSparseImageMemoryRequirements) {
    *n = 0;
}
pub unsafe extern "system" fn vkGetImageSparseMemoryRequirements2(_: VkDevice, _: *const VkImageSparseMemoryRequirementsInfo2, n: *mut u32, _: *mut VkSparseImageMemoryRequirements2) {
    *n = 0;
}
pub unsafe extern "system" fn vkGetDeviceImageSparseMemoryRequirements(_: VkDevice, _: *const VkDeviceImageMemoryRequirements, n: *mut u32, _: *mut VkSparseImageMemoryRequirements2) {
    *n = 0;
}
pub unsafe extern "system" fn vkBindImageMemory(_: VkDevice, m: VkImage, v: VkDeviceMemory, da: VkDeviceSize) -> VkResult {
    di::<Immagine>(m).da = di::<Memoria>(v).da + da;
    VK_SUCCESS
}
pub unsafe extern "system" fn vkBindImageMemory2(d: VkDevice, n: u32, i: *const VkBindImageMemoryInfo) -> VkResult {
    for i in fila(i, n) {
        if let Some(s) = attaccata::<VkBindImageMemorySwapchainInfoKHR>(i.pNext, VK_STRUCTURE_TYPE_BIND_IMAGE_MEMORY_SWAPCHAIN_INFO_KHR) {
            di::<Immagine>(i.image).da = di::<Immagine>(di::<Catena>(s.swapchain).immagini[s.imageIndex as usize]).da;
        } else {
            vkBindImageMemory(d, i.image, i.memory, i.memoryOffset);
        }
    }
    VK_SUCCESS
}
/// Dove sta un pezzo di un'immagine: lo può sapere chi ne ha una con le righe di seguito, e quelle sono di un pezzo solo.
fn dove(m: &Immagine, q: &VkImageSubresource) -> VkSubresourceLayout {
    let (riga, lungo) = (m.righe.unwrap_or(0) as u64, m.lunga * (q.mipLevel == 0) as u64);
    VkSubresourceLayout { offset: 0, size: lungo, rowPitch: riga, arrayPitch: lungo, depthPitch: lungo }
}
pub unsafe extern "system" fn vkGetImageSubresourceLayout(_: VkDevice, m: VkImage, q: *const VkImageSubresource, r: *mut VkSubresourceLayout) {
    *r = dove(di(m), &*q);
}
pub unsafe extern "system" fn vkGetImageSubresourceLayout2KHR(_: VkDevice, m: VkImage, q: *const VkImageSubresource2KHR, r: *mut VkSubresourceLayout2KHR) {
    (*r).subresourceLayout = dove(di(m), &(*q).imageSubresource);
}
pub unsafe extern "system" fn vkGetDeviceImageSubresourceLayoutKHR(_: VkDevice, i: *const VkDeviceImageSubresourceInfoKHR, r: *mut VkSubresourceLayout2KHR) {
    (*r).subresourceLayout = dove(&immagine(&*(*i).pCreateInfo), &(*(*i).pSubresource).imageSubresource);
}

// ---- Viste e lettori.

/// Piccoli pezzi di memoria tutti uguali: ognuno tiene chi descrive un'immagine, o chi dice come leggerla. Dopo chi descrive
/// un'immagine c'è da che parola della memoria comincia ciò che se ne vede, e dove finisce.
#[derive(Default)]
pub struct Cassetti(Vec<u32>);
const CASSETTO: u32 = DESCRITTA.next_multiple_of(16);
const TRATTO: usize = DESCRITTA as usize;
const FILA: u32 = 1 << 14;
impl Dispositivo {
    fn cassetto(&self, v: &[u32]) -> Option<u32> {
        let mut c = self.cassetti.lock().unwrap();
        if c.0.is_empty() {
            let da = (self.prendi(FILA as u64 * 4)? / 4) as u32;
            c.0.extend((da..da + FILA).step_by(CASSETTO as usize).rev());
        }
        let posto = c.0.pop()?;
        // SAFETY: un cassetto libero è solo nostro.
        unsafe { self.parole(posto, v.len() as u32) }.copy_from_slice(v);
        Some(posto)
    }
    /// Le parole della memoria dell'app che si vedono da un'immagine o da un buffer letto a pixel.
    pub fn tratto(&self, posto: u32) -> [u64; 2] {
        // Di un descrittore che nessuno ha scritto non si vede niente.
        if posto == 0 || (posto + CASSETTO) as u64 * 4 > self.lunga {
            return [0; 2];
        }
        // SAFETY: parole della nostra memoria.
        let v = unsafe { self.parole(posto + TRATTO as u32, 2) };
        [v[0], v[1]].map(u64::from)
    }
    /// Un'immagine che non c'è: non ha misure, vale sempre zero, e chi ci scrive finisce in fondo al cassetto.
    pub fn niente(&self) -> Option<u32> {
        let mut parole = [0; CASSETTO as usize];
        parole[COME as usize] = come(&Formato::RGBA8, 4, [4; 4], true, false)?;
        let posto = self.cassetto(&parole)?;
        // SAFETY: come sopra.
        unsafe { self.parole(posto + 4, 16) }.fill(posto + CASSETTO - 4);
        Some(posto)
    }
}
/// Una vista: da che parola comincia chi la descrive, e di che cosa è.
pub struct Vista {
    pub posto: u32,
    immagine: VkImage,
    formato: VkFormat,
    livello: u32,
    /// Il primo strato, o la prima fetta.
    strato: u32,
}
/// Un'immagine su cui si disegna: un livello, dallo strato di una vista in poi.
#[derive(Clone, Copy)]
pub struct Bersaglio {
    pub aspetto: VkImageAspectFlags,
    pub formato: VkFormat,
    pub t: Tessuto,
    /// Da che parola comincia, e quante ne ha un campione di uno strato: ogni strato ne ha tanti, di seguito.
    pub da: u32,
    pub fetta: u32,
    pub campioni: u32,
    pub lati: [u32; 2],
}
impl Vista {
    pub unsafe fn bersaglio(&self, aspetto: VkImageAspectFlags) -> Option<Bersaglio> {
        let m = di::<Immagine>(self.immagine);
        let p = m.piano(aspetto).filter(|_| m.righe.is_none())?;
        let (_, t) = piani(self.formato).into_iter().find(|p| p.0 == aspetto)?;
        let ([larga, alta, _], fetta) = (p.m.lati(self.livello), p.m.fetta(self.livello));
        let da = m.inizio(p) + p.m.livello(self.livello) + fetta * (self.strato * p.m.campioni) as u64;
        Some(Bersaglio { aspetto, formato: self.formato, t, da: da as u32, fetta: fetta as u32, campioni: p.m.campioni, lati: [larga, alta] })
    }
}
/// Di un lettore e di una memoria letta a pixel basta sapere da che parola comincia chi li descrive.
unsafe fn tieni(d: VkDevice, parole: &[u32], dove: *mut u64) -> VkResult {
    let Some(posto) = di::<Dispositivo>(d as u64).cassetto(parole) else { return VK_ERROR_OUT_OF_DEVICE_MEMORY };
    *dove = nuovo(posto);
    VK_SUCCESS
}
unsafe fn butta_posto(d: VkDevice, v: u64) {
    if v != 0 {
        di::<Dispositivo>(d as u64).cassetti.lock().unwrap().0.push(*di::<u32>(v));
        butta::<u32>(v);
    }
}
/// `quanti` da `da` in poi: col numero più grande che c'è, tutti.
pub fn resto(da: u32, quanti: u32, tutti: u32) -> [u32; 2] {
    [da, if quanti == !0 { tutti - da } else { quanti }]
}
pub unsafe extern "system" fn vkCreateImageView(d: VkDevice, i: *const VkImageViewCreateInfo, _: Ali, v: *mut VkImageView) -> VkResult {
    let (i, m) = (&*i, di::<Immagine>((*i).image));
    let s = i.subresourceRange;
    let (Some(p), Some((_, t))) = (m.piano(s.aspectMask), piani(i.format).into_iter().find(|p| p.0 & s.aspectMask != 0)) else { return VK_ERROR_FORMAT_NOT_SUPPORTED };
    let livelli = resto(s.baseMipLevel, s.levelCount, p.m.livelli);
    // Di un'immagine solida una vista piana guarda delle fette.
    let fette = if i.viewType == VK_IMAGE_VIEW_TYPE_3D { [0, p.m.lati(livelli[0])[2]] } else { resto(s.baseArrayLayer, s.layerCount, if m.solida { p.m.lati(livelli[0])[2] } else { p.m.strati }) };
    let c = i.components;
    let volta = [c.r, c.g, c.b, c.a];
    let volta = core::array::from_fn(|k| match volta[k] {
        VK_COMPONENT_SWIZZLE_ZERO => 4,
        VK_COMPONENT_SWIZZLE_ONE => 5,
        q @ VK_COMPONENT_SWIZZLE_R..=VK_COMPONENT_SWIZZLE_A => (q - VK_COMPONENT_SWIZZLE_R) as u32,
        _ => k as u32,
    });
    let Some(come) = come(&t.f, t.f.parole() * 4, volta, livelli[1] == 1, t.passi > 0) else { return VK_ERROR_FORMAT_NOT_SUPPORTED };
    let mut parole = descrivi(&p.m, m.inizio(p) as u32, come, livelli, fette).to_vec();
    parole.extend([livelli[0], livelli[0] + livelli[1]].map(|l| (m.inizio(p) + p.m.livello(l)) as u32));
    let Some(posto) = di::<Dispositivo>(d as u64).cassetto(&parole) else { return VK_ERROR_OUT_OF_DEVICE_MEMORY };
    *v = nuovo(Vista { posto, immagine: i.image, formato: i.format, livello: livelli[0], strato: fette[0] });
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyImageView(d: VkDevice, v: VkImageView, _: Ali) {
    if v != 0 {
        di::<Dispositivo>(d as u64).cassetti.lock().unwrap().0.push(di::<Vista>(v).posto);
        butta::<Vista>(v);
    }
}
/// Una memoria letta a pixel.
pub unsafe extern "system" fn vkCreateBufferView(d: VkDevice, i: *const VkBufferViewCreateInfo, _: Ali, v: *mut VkBufferView) -> VkResult {
    let (i, b) = (&*i, di::<Buffer>((*i).buffer));
    let Some((t, _)) = colori(i.format) else { return VK_ERROR_FORMAT_NOT_SUPPORTED };
    let Some(come) = come(&t.f, t.byte, [0, 1, 2, 3], true, false) else { return VK_ERROR_FORMAT_NOT_SUPPORTED };
    let (mut parole, da, lungo) = ([0; TRATTO + 2], b.da + i.offset, b.resto(i.offset, i.range));
    (parole[0], parole[1], parole[2]) = ((lungo / t.byte as u64) as u32, 1 | 1 << 8 | 1 << 16, come);
    parole[4] = (da / 4) as u32;
    parole[TRATTO..].copy_from_slice(&[(da / 4) as u32, (da + lungo).div_ceil(4) as u32]);
    tieni(d, &parole, v)
}
pub unsafe extern "system" fn vkDestroyBufferView(d: VkDevice, v: VkBufferView, _: Ali) {
    butta_posto(d, v);
}
pub unsafe extern "system" fn vkCreateSampler(d: VkDevice, i: *const VkSamplerCreateInfo, _: Ali, s: *mut VkSampler) -> VkResult {
    let i = &*i;
    let bordo = [i.addressModeU, i.addressModeV, i.addressModeW].map(|b| match b {
        VK_SAMPLER_ADDRESS_MODE_REPEAT => Bordo::Ripete,
        VK_SAMPLER_ADDRESS_MODE_MIRRORED_REPEAT => Bordo::Specchio,
        VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_BORDER => Bordo::Colore,
        VK_SAMPLER_ADDRESS_MODE_MIRROR_CLAMP_TO_EDGE => Bordo::SpecchioFermo,
        _ => Bordo::Fermo,
    });
    let come = Lettura {
        bordo,
        sfuma: [i.magFilter, i.minFilter].map(|f| f == VK_FILTER_LINEAR),
        sfuma_livelli: i.mipmapMode == VK_SAMPLER_MIPMAP_MODE_LINEAR,
        confronta: (i.compareEnable != 0).then_some(i.compareOp as u32),
        pixel: i.unnormalizedCoordinates != 0,
        limiti: i.mipLodBias != 0.0 || i.minLod > 0.0 || i.maxLod < 16.0,
        tanti: if i.anisotropyEnable != 0 { i.maxAnisotropy as u32 } else { 0 },
    };
    let (uno, zero) = (1.0f32.to_bits(), 0);
    let colore = match i.borderColor {
        VK_BORDER_COLOR_FLOAT_OPAQUE_BLACK => [zero, zero, zero, uno],
        VK_BORDER_COLOR_INT_OPAQUE_BLACK => [0, 0, 0, 1],
        VK_BORDER_COLOR_FLOAT_OPAQUE_WHITE => [uno; 4],
        VK_BORDER_COLOR_INT_OPAQUE_WHITE => [1; 4],
        VK_BORDER_COLOR_FLOAT_CUSTOM_EXT | VK_BORDER_COLOR_INT_CUSTOM_EXT => {
            attaccata::<VkSamplerCustomBorderColorCreateInfoEXT>(i.pNext, VK_STRUCTURE_TYPE_SAMPLER_CUSTOM_BORDER_COLOR_CREATE_INFO_EXT).map_or([0; 4], |c| c.customBorderColor.uint32)
        }
        _ => [0; 4],
    };
    let mut parole = [0; LETTORE as usize];
    parole[..4].copy_from_slice(&[come.stato(), i.mipLodBias.to_bits(), i.minLod.to_bits(), i.maxLod.to_bits()]);
    parole[4..].copy_from_slice(&colore);
    tieni(d, &parole, s)
}
pub unsafe extern "system" fn vkDestroySampler(d: VkDevice, s: VkSampler, _: Ali) {
    butta_posto(d, s);
}

// ---- Che cosa si può fare con ogni formato.

pub unsafe extern "system" fn vkGetPhysicalDeviceFormatProperties(_: VkPhysicalDevice, f: VkFormat, p: *mut VkFormatProperties) {
    const COPIA: u32 = VK_FORMAT_FEATURE_TRANSFER_SRC_BIT | VK_FORMAT_FEATURE_TRANSFER_DST_BIT;
    let (mut righe, mut blocchi, mut memorie) = (0, 0, 0);
    if let Some((t, che)) = colori(f).filter(|_| ![VK_FORMAT_D16_UNORM, VK_FORMAT_D32_SFLOAT, VK_FORMAT_X8_D24_UNORM_PACK32, VK_FORMAT_R4G4_UNORM_PACK8].contains(&f)) {
        let scrive = !matches!(t.f.numeri, Numeri::Srgb | Numeri::Condiviso);
        memorie |= if scrive { VK_FORMAT_FEATURE_VERTEX_BUFFER_BIT } else { 0 };
        if t.f.caso().is_some() && t.byte.is_power_of_two() && !che.ends_with("SCALED") {
            let intero = matches!(t.f.numeri, Numeri::Uint | Numeri::Sint);
            righe = COPIA;
            blocchi = COPIA | VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT | VK_FORMAT_FEATURE_BLIT_SRC_BIT | if intero { 0 } else { VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT };
            memorie |= VK_FORMAT_FEATURE_UNIFORM_TEXEL_BUFFER_BIT;
            if t.f.numeri != Numeri::Condiviso {
                blocchi |= VK_FORMAT_FEATURE_BLIT_DST_BIT | VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT | if intero { 0 } else { VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BLEND_BIT };
            }
            if scrive {
                blocchi |= VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT;
                memorie |= VK_FORMAT_FEATURE_STORAGE_TEXEL_BUFFER_BIT;
            }
            if intero && t.f.canali[0].1 == 32 && t.byte == 4 {
                blocchi |= VK_FORMAT_FEATURE_STORAGE_IMAGE_ATOMIC_BIT;
                memorie |= VK_FORMAT_FEATURE_STORAGE_TEXEL_BUFFER_ATOMIC_BIT;
            }
        }
    } else if let Some((aspetto, _)) = piani(f).first() {
        let sfuma = if *aspetto == VK_IMAGE_ASPECT_DEPTH_BIT { VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT } else { 0 };
        blocchi = COPIA | sfuma | VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT | VK_FORMAT_FEATURE_BLIT_SRC_BIT | VK_FORMAT_FEATURE_BLIT_DST_BIT | VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT;
    }
    *p = VkFormatProperties { linearTilingFeatures: righe, optimalTilingFeatures: blocchi, bufferFeatures: memorie };
}
pub unsafe extern "system" fn vkGetPhysicalDeviceFormatProperties2(s: VkPhysicalDevice, f: VkFormat, p: *mut VkFormatProperties2) {
    vkGetPhysicalDeviceFormatProperties(s, f, &mut (*p).formatProperties);
    if let Some(t) = attaccata::<VkFormatProperties3>((*p).pNext, VK_STRUCTURE_TYPE_FORMAT_PROPERTIES_3) {
        let v = (*p).formatProperties;
        [t.linearTilingFeatures, t.optimalTilingFeatures, t.bufferFeatures] = [v.linearTilingFeatures, v.optimalTilingFeatures, v.bufferFeatures].map(|v| {
            let scrive = v & (VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT | VK_FORMAT_FEATURE_STORAGE_TEXEL_BUFFER_BIT) != 0;
            let confronta = v & VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT != 0;
            v as u64 | if scrive { VK_FORMAT_FEATURE_2_STORAGE_READ_WITHOUT_FORMAT_BIT | VK_FORMAT_FEATURE_2_STORAGE_WRITE_WITHOUT_FORMAT_BIT } else { 0 } | if confronta { VK_FORMAT_FEATURE_2_SAMPLED_IMAGE_DEPTH_COMPARISON_BIT } else { 0 }
        });
    }
}
pub unsafe extern "system" fn vkGetPhysicalDeviceImageFormatProperties(s: VkPhysicalDevice, f: VkFormat, tipo: VkImageType, posa: VkImageTiling, uso: VkImageUsageFlags, altro: VkImageCreateFlags, p: *mut VkImageFormatProperties) -> VkResult {
    p.write_bytes(0, 1);
    let mut c = std::mem::zeroed();
    vkGetPhysicalDeviceFormatProperties(s, f, &mut c);
    let righe = posa == VK_IMAGE_TILING_LINEAR;
    let sa = if righe { c.linearTilingFeatures } else { c.optimalTilingFeatures };
    let vuole = [
        (VK_IMAGE_USAGE_SAMPLED_BIT, VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT),
        (VK_IMAGE_USAGE_STORAGE_BIT, VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT),
        (VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT, VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT),
        (VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT, VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT),
        (VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT, VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT | VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT),
    ];
    if sa == 0 || vuole.iter().any(|(u, q)| uso & u != 0 && sa & q == 0) || righe && tipo != VK_IMAGE_TYPE_2D {
        return VK_ERROR_FORMAT_NOT_SUPPORTED;
    }
    let lato = crate::istanza::LATO;
    let e = |w, h, d| VkExtent3D { width: w, height: h, depth: d };
    let (maxExtent, maxMipLevels, maxArrayLayers) = match tipo {
        _ if righe => (e(lato, lato, 1), 1, 1),
        VK_IMAGE_TYPE_1D => (e(lato, 1, 1), 15, 2048),
        VK_IMAGE_TYPE_3D => (e(2048, 2048, 2048), 12, 1),
        _ => (e(lato, lato, 1), 15, 2048),
    };
    let ci_si_disegna = sa & (VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT | VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT) != 0;
    let tanti = ci_si_disegna && !righe && tipo == VK_IMAGE_TYPE_2D && altro & VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT == 0 && uso & VK_IMAGE_USAGE_STORAGE_BIT == 0;
    *p = VkImageFormatProperties { maxExtent, maxMipLevels, maxArrayLayers, sampleCounts: if tanti { crate::istanza::CAMPIONI } else { VK_SAMPLE_COUNT_1_BIT }, maxResourceSize: 1 << 31 };
    VK_SUCCESS
}
pub unsafe extern "system" fn vkGetPhysicalDeviceImageFormatProperties2(s: VkPhysicalDevice, i: *const VkPhysicalDeviceImageFormatInfo2, p: *mut VkImageFormatProperties2) -> VkResult {
    let i = &*i;
    vkGetPhysicalDeviceImageFormatProperties(s, i.format, i.type_, i.tiling, i.usage, i.flags, &mut (*p).imageFormatProperties)
}

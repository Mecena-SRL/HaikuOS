//! La memoria. Un dispositivo ne ha una sola, fino a 4 GB: la prende tutta subito, ma le pagine nascono quando qualcuno le tocca. Ogni
//! memoria, buffer, tavola o gruppo di descrittori dell'app ne è un pezzo, e i programmi la vedono come un buffer solo.
use crate::istanza::Dispositivo;
use crate::vk::*;
use crate::{attaccata, butta, di, nuovo, Ali};
use std::ffi::c_void;

/// I pezzi cominciano e finiscono a una pagina: quando si liberano, le pagine tornano al sistema.
pub const PAGINA: u64 = 4096;
/// Quanto vuole stare allineato un buffer.
pub const PASSO: u64 = 64;

pub struct Memoria {
    pub da: u64,
    pub lunga: u64,
}
pub struct Buffer {
    /// Da che byte comincia, da quando l'app gli dà una memoria.
    pub da: u64,
    pub lungo: u64,
}
impl Buffer {
    /// `VK_WHOLE_SIZE` è tutto ciò che resta.
    pub fn resto(&self, da: u64, lungo: u64) -> u64 {
        if lungo == VK_WHOLE_SIZE { self.lungo - da } else { lungo }
    }
}

impl Dispositivo {
    /// Un pezzo di memoria, a pagine intere.
    pub fn prendi(&self, byte: u64) -> Option<u64> {
        self.spazio.lock().unwrap().alloc(byte.next_multiple_of(PAGINA), PAGINA)
    }
    pub fn rendi(&self, da: u64, byte: u64) {
        self.pagine.svuota(da as usize, byte.next_multiple_of(PAGINA) as usize);
        self.spazio.lock().unwrap().free(da);
    }
    /// Dove il processore vede un byte.
    pub fn posto(&self, da: u64) -> *mut u8 {
        // SAFETY: gli indirizzi che girano vengono da `prendi`.
        unsafe { self.pagine.0.add(da as usize) }
    }
    /// `n` parole, da un indirizzo in parole.
    #[allow(clippy::mut_from_ref)]
    pub unsafe fn parole(&self, da: u32, n: u32) -> &mut [u32] {
        std::slice::from_raw_parts_mut((self.pagine.0 as *mut u32).add(da as usize), n as usize)
    }
}

pub unsafe extern "system" fn vkAllocateMemory(d: VkDevice, i: *const VkMemoryAllocateInfo, _: Ali, m: *mut VkDeviceMemory) -> VkResult {
    let (d, lunga) = (di::<Dispositivo>(d as u64), (*i).allocationSize);
    let Some(da) = d.prendi(lunga) else { return VK_ERROR_OUT_OF_DEVICE_MEMORY };
    *m = nuovo(Memoria { da, lunga });
    VK_SUCCESS
}
pub unsafe extern "system" fn vkFreeMemory(d: VkDevice, m: VkDeviceMemory, _: Ali) {
    if m != 0 {
        let v = di::<Memoria>(m);
        di::<Dispositivo>(d as u64).rendi(v.da, v.lunga);
        butta::<Memoria>(m);
    }
}
pub unsafe extern "system" fn vkMapMemory(d: VkDevice, m: VkDeviceMemory, da: VkDeviceSize, _: VkDeviceSize, _: VkMemoryMapFlags, p: *mut *mut c_void) -> VkResult {
    *p = di::<Dispositivo>(d as u64).posto(di::<Memoria>(m).da + da).cast();
    VK_SUCCESS
}
pub unsafe extern "system" fn vkMapMemory2KHR(d: VkDevice, i: *const VkMemoryMapInfoKHR, p: *mut *mut c_void) -> VkResult {
    vkMapMemory(d, (*i).memory, (*i).offset, (*i).size, (*i).flags, p)
}
pub unsafe extern "system" fn vkUnmapMemory(_: VkDevice, _: VkDeviceMemory) {}
pub unsafe extern "system" fn vkUnmapMemory2KHR(_: VkDevice, _: *const VkMemoryUnmapInfoKHR) -> VkResult {
    VK_SUCCESS
}
pub unsafe extern "system" fn vkFlushMappedMemoryRanges(_: VkDevice, _: u32, _: *const VkMappedMemoryRange) -> VkResult {
    VK_SUCCESS
}
pub unsafe extern "system" fn vkInvalidateMappedMemoryRanges(_: VkDevice, _: u32, _: *const VkMappedMemoryRange) -> VkResult {
    VK_SUCCESS
}
pub unsafe extern "system" fn vkGetDeviceMemoryCommitment(_: VkDevice, m: VkDeviceMemory, n: *mut VkDeviceSize) {
    *n = di::<Memoria>(m).lunga;
}
pub unsafe extern "system" fn vkGetDeviceMemoryOpaqueCaptureAddress(_: VkDevice, i: *const VkDeviceMemoryOpaqueCaptureAddressInfo) -> u64 {
    di::<Memoria>((*i).memory).da
}

// ---- Buffer.

pub unsafe extern "system" fn vkCreateBuffer(_: VkDevice, i: *const VkBufferCreateInfo, _: Ali, b: *mut VkBuffer) -> VkResult {
    *b = nuovo(Buffer { da: 0, lungo: (*i).size });
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyBuffer(_: VkDevice, b: VkBuffer, _: Ali) {
    butta::<Buffer>(b);
}
/// Un solo tipo di memoria: la vedono tutti.
pub fn richiesta(byte: u64, allineata: u64) -> VkMemoryRequirements {
    VkMemoryRequirements { size: byte.next_multiple_of(allineata), alignment: allineata, memoryTypeBits: 1 }
}
pub unsafe extern "system" fn vkGetBufferMemoryRequirements(_: VkDevice, b: VkBuffer, r: *mut VkMemoryRequirements) {
    *r = richiesta(di::<Buffer>(b).lungo, PASSO);
}
pub unsafe extern "system" fn vkGetBufferMemoryRequirements2(d: VkDevice, i: *const VkBufferMemoryRequirementsInfo2, r: *mut VkMemoryRequirements2) {
    vkGetBufferMemoryRequirements(d, (*i).buffer, &mut (*r).memoryRequirements);
    a_parte(r);
}
pub unsafe extern "system" fn vkGetDeviceBufferMemoryRequirements(_: VkDevice, i: *const VkDeviceBufferMemoryRequirements, r: *mut VkMemoryRequirements2) {
    (*r).memoryRequirements = richiesta((*(*i).pCreateInfo).size, PASSO);
    a_parte(r);
}
/// Una memoria tutta sua non serve a nessuno.
pub unsafe fn a_parte(r: *mut VkMemoryRequirements2) {
    if let Some(p) = attaccata::<VkMemoryDedicatedRequirements>((*r).pNext, VK_STRUCTURE_TYPE_MEMORY_DEDICATED_REQUIREMENTS) {
        (p.prefersDedicatedAllocation, p.requiresDedicatedAllocation) = (VK_FALSE, VK_FALSE);
    }
}
pub unsafe extern "system" fn vkBindBufferMemory(_: VkDevice, b: VkBuffer, m: VkDeviceMemory, da: VkDeviceSize) -> VkResult {
    di::<Buffer>(b).da = di::<Memoria>(m).da + da;
    VK_SUCCESS
}
pub unsafe extern "system" fn vkBindBufferMemory2(d: VkDevice, n: u32, i: *const VkBindBufferMemoryInfo) -> VkResult {
    for i in crate::fila(i, n) {
        vkBindBufferMemory(d, i.buffer, i.memory, i.memoryOffset);
    }
    VK_SUCCESS
}
pub unsafe extern "system" fn vkGetBufferDeviceAddress(_: VkDevice, i: *const VkBufferDeviceAddressInfo) -> VkDeviceAddress {
    di::<Buffer>((*i).buffer).da
}
pub unsafe extern "system" fn vkGetBufferOpaqueCaptureAddress(d: VkDevice, i: *const VkBufferDeviceAddressInfo) -> u64 {
    vkGetBufferDeviceAddress(d, i)
}

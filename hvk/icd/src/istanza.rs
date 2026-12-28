//! L'istanza, la scheda come l'app la vede, e il dispositivo.
use crate::coda::Coda;
use crate::copie::Interno;
use crate::immagini::Cassetti;
use crate::lavoro::{Pagine, Processore};
use crate::memoria::PAGINA;
use crate::vk::*;
use crate::{attaccata, butta, catena, di, elenca, elenca_con, nome, nuovo, Ali, CARICATORE};
use h3d::quadro::{Motore, RIQUADRI};
use haiku_gpu::hal::{Gpu, Mem, Part, Pipe, Space};
use hvk::calcolo::{COSTANTI, GRUPPI, MOBILI};
use std::collections::BTreeMap;
use std::ffi::c_char;
use std::sync::Mutex;

/// La versione di Vulkan che c'è davvero.
const VERSIONE: u32 = 1 << 22 | 1 << 12;
/// Chi fa la scheda: un numero di Khronos non lo abbiamo, sono le lettere «HA».
pub const MARCA: u32 = 0x4148;
pub const MODELLO: u32 = 1;
/// Ciò che distingue questa versione della libreria dalle altre.
pub const IMPRONTA: [u32; 4] = [0x4B49_4148, 0x534F_2055, 0x004B_5648, 1];

const DELL_ISTANZA: &[(&str, u32)] = &[
    ("VK_KHR_get_physical_device_properties2", 2),
    ("VK_KHR_device_group_creation", 1),
    ("VK_KHR_external_memory_capabilities", 1),
    ("VK_KHR_external_semaphore_capabilities", 1),
    ("VK_KHR_external_fence_capabilities", 1),
    ("VK_KHR_get_surface_capabilities2", 1),
    ("VK_KHR_surface", 25),
    ("VK_KHR_wayland_surface", 6),
    ("VK_KHR_xcb_surface", 6),
    ("VK_KHR_xlib_surface", 6),
    ("VK_EXT_headless_surface", 1),
];
const DELLA_SCHEDA: &[(&str, u32)] = &[
    ("VK_KHR_bind_memory2", 1),
    ("VK_KHR_buffer_device_address", 1),
    ("VK_KHR_calibrated_timestamps", 1),
    ("VK_KHR_copy_commands2", 1),
    ("VK_KHR_create_renderpass2", 1),
    ("VK_KHR_dedicated_allocation", 3),
    ("VK_KHR_depth_stencil_resolve", 1),
    ("VK_KHR_descriptor_update_template", 1),
    ("VK_KHR_device_group", 4),
    ("VK_KHR_draw_indirect_count", 1),
    ("VK_KHR_driver_properties", 1),
    ("VK_KHR_dynamic_rendering", 1),
    ("VK_KHR_external_fence", 1),
    ("VK_KHR_external_memory", 1),
    ("VK_KHR_external_semaphore", 1),
    ("VK_KHR_format_feature_flags2", 2),
    ("VK_KHR_get_memory_requirements2", 1),
    ("VK_KHR_image_format_list", 1),
    ("VK_KHR_imageless_framebuffer", 1),
    ("VK_KHR_maintenance1", 2),
    ("VK_KHR_maintenance2", 1),
    ("VK_KHR_maintenance3", 1),
    ("VK_KHR_maintenance4", 2),
    ("VK_KHR_maintenance5", 1),
    ("VK_KHR_maintenance6", 1),
    ("VK_KHR_map_memory2", 1),
    ("VK_KHR_push_descriptor", 2),
    ("VK_KHR_relaxed_block_layout", 1),
    ("VK_KHR_sampler_mirror_clamp_to_edge", 3),
    ("VK_KHR_separate_depth_stencil_layouts", 1),
    ("VK_KHR_shader_draw_parameters", 1),
    ("VK_KHR_shader_float_controls", 4),
    ("VK_KHR_shader_non_semantic_info", 1),
    ("VK_KHR_shader_terminate_invocation", 1),
    ("VK_KHR_spirv_1_4", 1),
    ("VK_KHR_storage_buffer_storage_class", 1),
    ("VK_KHR_swapchain", 70),
    ("VK_KHR_swapchain_mutable_format", 1),
    ("VK_KHR_synchronization2", 1),
    ("VK_KHR_timeline_semaphore", 2),
    ("VK_KHR_unified_image_layouts", 1),
    ("VK_KHR_uniform_buffer_standard_layout", 1),
    ("VK_KHR_variable_pointers", 1),
    ("VK_KHR_zero_initialize_workgroup_memory", 1),
    ("VK_EXT_4444_formats", 1),
    ("VK_EXT_border_color_swizzle", 1),
    ("VK_EXT_calibrated_timestamps", 2),
    ("VK_EXT_conditional_rendering", 2),
    ("VK_EXT_custom_border_color", 12),
    ("VK_EXT_depth_clip_control", 1),
    ("VK_EXT_depth_clip_enable", 1),
    ("VK_EXT_extended_dynamic_state", 1),
    ("VK_EXT_extended_dynamic_state2", 1),
    ("VK_EXT_extended_dynamic_state3", 2),
    ("VK_EXT_host_query_reset", 1),
    ("VK_EXT_image_robustness", 1),
    ("VK_EXT_index_type_uint8", 1),
    ("VK_EXT_line_rasterization", 1),
    ("VK_EXT_load_store_op_none", 1),
    ("VK_EXT_pipeline_creation_cache_control", 3),
    ("VK_EXT_primitives_generated_query", 1),
    ("VK_EXT_private_data", 1),
    ("VK_EXT_provoking_vertex", 1),
    ("VK_EXT_robustness2", 1),
    ("VK_EXT_scalar_block_layout", 1),
    ("VK_EXT_shader_demote_to_helper_invocation", 1),
    ("VK_EXT_subgroup_size_control", 2),
    ("VK_EXT_tooling_info", 1),
    ("VK_EXT_transform_feedback", 1),
    ("VK_EXT_vertex_attribute_divisor", 3),
];
unsafe fn estensioni(e: &[(&str, u32)], n: *mut u32, p: *mut VkExtensionProperties) -> VkResult {
    let e: Vec<_> = e.iter().map(|e| VkExtensionProperties { extensionName: nome(e.0), specVersion: e.1 }).collect();
    elenca(&e, n, p)
}

// ---- L'istanza.

#[repr(C)]
struct Istanza {
    caricatore: usize,
    scheda: Scheda,
}
#[repr(C)]
struct Scheda {
    caricatore: usize,
    /// Byte di memoria che un dispositivo può prendere.
    memoria: u64,
}
pub unsafe extern "system" fn vkEnumerateInstanceVersion(v: *mut u32) -> VkResult {
    *v = 1 << 22 | 3 << 12;
    VK_SUCCESS
}
pub unsafe extern "system" fn vkEnumerateInstanceExtensionProperties(_: *const c_char, n: *mut u32, p: *mut VkExtensionProperties) -> VkResult {
    estensioni(DELL_ISTANZA, n, p)
}
pub unsafe extern "system" fn vkEnumerateInstanceLayerProperties(n: *mut u32, _: *mut VkLayerProperties) -> VkResult {
    *n = 0;
    VK_SUCCESS
}
pub unsafe extern "system" fn vkCreateInstance(_: *const VkInstanceCreateInfo, _: Ali, i: *mut VkInstance) -> VkResult {
    // Tre quarti della memoria del computer: i programmi la indirizzano con 32 bit, e oltre non vanno.
    let ram = std::fs::read_to_string("/proc/meminfo").ok().and_then(|t| t.split_whitespace().nth(1)?.parse::<u64>().ok()).map_or(2 << 30, |k| k * 1024);
    let memoria = (ram / 4 * 3).min((1 << 32) - PAGINA) / PAGINA * PAGINA;
    *i = nuovo(Istanza { caricatore: CARICATORE, scheda: Scheda { caricatore: CARICATORE, memoria } }) as VkInstance;
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyInstance(i: VkInstance, _: Ali) {
    butta::<Istanza>(i as u64);
}
pub unsafe extern "system" fn vkEnumeratePhysicalDevices(i: VkInstance, n: *mut u32, p: *mut VkPhysicalDevice) -> VkResult {
    elenca(&[&raw mut di::<Istanza>(i as u64).scheda as VkPhysicalDevice], n, p)
}
pub unsafe extern "system" fn vkEnumeratePhysicalDeviceGroups(i: VkInstance, n: *mut u32, p: *mut VkPhysicalDeviceGroupProperties) -> VkResult {
    let s = &raw mut di::<Istanza>(i as u64).scheda;
    elenca_con(1, n, p, |_, g| {
        (g.physicalDeviceCount, g.subsetAllocation) = (1, VK_FALSE);
        g.physicalDevices = [std::ptr::null_mut(); VK_MAX_DEVICE_GROUP_SIZE as usize];
        g.physicalDevices[0] = s.cast();
    })
}
pub unsafe extern "system" fn vkEnumerateDeviceExtensionProperties(_: VkPhysicalDevice, _: *const c_char, n: *mut u32, p: *mut VkExtensionProperties) -> VkResult {
    estensioni(DELLA_SCHEDA, n, p)
}
pub unsafe extern "system" fn vkEnumerateDeviceLayerProperties(_: VkPhysicalDevice, n: *mut u32, _: *mut VkLayerProperties) -> VkResult {
    *n = 0;
    VK_SUCCESS
}

// ---- Che cosa sa fare.

pub unsafe extern "system" fn vkGetPhysicalDeviceFeatures(_: VkPhysicalDevice, f: *mut VkPhysicalDeviceFeatures) {
    f.write_bytes(0, 1);
    let f = &mut *f;
    for v in [
        &mut f.robustBufferAccess,
        &mut f.imageCubeArray,
        &mut f.shaderImageGatherExtended,
        &mut f.shaderResourceMinLod,
        &mut f.shaderStorageImageExtendedFormats,
        &mut f.shaderStorageImageReadWithoutFormat,
        &mut f.shaderStorageImageWriteWithoutFormat,
        &mut f.shaderUniformBufferArrayDynamicIndexing,
        &mut f.shaderStorageBufferArrayDynamicIndexing,
        &mut f.shaderSampledImageArrayDynamicIndexing,
        &mut f.shaderStorageImageArrayDynamicIndexing,
        &mut f.independentBlend,
        &mut f.dualSrcBlend,
        &mut f.geometryShader,
        &mut f.shaderTessellationAndGeometryPointSize,
        &mut f.sampleRateShading,
        &mut f.fullDrawIndexUint32,
        &mut f.multiDrawIndirect,
        &mut f.drawIndirectFirstInstance,
        &mut f.vertexPipelineStoresAndAtomics,
        &mut f.fragmentStoresAndAtomics,
        &mut f.shaderClipDistance,
        &mut f.shaderCullDistance,
        &mut f.logicOp,
        &mut f.alphaToOne,
        &mut f.depthClamp,
        &mut f.depthBiasClamp,
        &mut f.occlusionQueryPrecise,
        &mut f.fillModeNonSolid,
        &mut f.samplerAnisotropy,
        &mut f.multiViewport,
        &mut f.wideLines,
        &mut f.largePoints,
    ] {
        *v = VK_TRUE;
    }
}
/// Dopo l'intestazione, tutto a zero; poi chi sa qualcosa lo dice.
unsafe fn pulita<'a, T>(p: *mut VkBaseOutStructure) -> &'a mut T {
    let testa = size_of::<VkBaseOutStructure>();
    (p as *mut u8).add(testa).write_bytes(0, size_of::<T>() - testa);
    &mut *(p as *mut T)
}
macro_rules! si { ($p:expr, $t:ty: $($c:ident)*) => {{ let _s = pulita::<$t>($p); $(_s.$c = VK_TRUE;)* }} }
pub unsafe extern "system" fn vkGetPhysicalDeviceFeatures2(s: VkPhysicalDevice, f: *mut VkPhysicalDeviceFeatures2) {
    vkGetPhysicalDeviceFeatures(s, &mut (*f).features);
    for p in catena((*f).pNext.cast_const()) {
        match (*p).sType {
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_16BIT_STORAGE_FEATURES => si!(p, VkPhysicalDevice16BitStorageFeatures:),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MULTIVIEW_FEATURES => si!(p, VkPhysicalDeviceMultiviewFeatures:),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VARIABLE_POINTERS_FEATURES => si!(p, VkPhysicalDeviceVariablePointersFeatures:),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROTECTED_MEMORY_FEATURES => si!(p, VkPhysicalDeviceProtectedMemoryFeatures:),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SAMPLER_YCBCR_CONVERSION_FEATURES => si!(p, VkPhysicalDeviceSamplerYcbcrConversionFeatures:),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_DRAW_PARAMETERS_FEATURES => si!(p, VkPhysicalDeviceShaderDrawParametersFeatures: shaderDrawParameters),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TIMELINE_SEMAPHORE_FEATURES => si!(p, VkPhysicalDeviceTimelineSemaphoreFeatures: timelineSemaphore),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_HOST_QUERY_RESET_FEATURES => si!(p, VkPhysicalDeviceHostQueryResetFeatures: hostQueryReset),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SCALAR_BLOCK_LAYOUT_FEATURES => si!(p, VkPhysicalDeviceScalarBlockLayoutFeatures: scalarBlockLayout),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_UNIFORM_BUFFER_STANDARD_LAYOUT_FEATURES => {
                si!(p, VkPhysicalDeviceUniformBufferStandardLayoutFeatures: uniformBufferStandardLayout)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SYNCHRONIZATION_2_FEATURES => si!(p, VkPhysicalDeviceSynchronization2Features: synchronization2),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_4_FEATURES => si!(p, VkPhysicalDeviceMaintenance4Features: maintenance4),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_5_FEATURES_KHR => si!(p, VkPhysicalDeviceMaintenance5FeaturesKHR: maintenance5),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_6_FEATURES_KHR => si!(p, VkPhysicalDeviceMaintenance6FeaturesKHR: maintenance6),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_TERMINATE_INVOCATION_FEATURES => si!(p, VkPhysicalDeviceShaderTerminateInvocationFeatures: shaderTerminateInvocation),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_DEMOTE_TO_HELPER_INVOCATION_FEATURES => {
                si!(p, VkPhysicalDeviceShaderDemoteToHelperInvocationFeatures: shaderDemoteToHelperInvocation)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ZERO_INITIALIZE_WORKGROUP_MEMORY_FEATURES => {
                si!(p, VkPhysicalDeviceZeroInitializeWorkgroupMemoryFeatures: shaderZeroInitializeWorkgroupMemory)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_SIZE_CONTROL_FEATURES => si!(p, VkPhysicalDeviceSubgroupSizeControlFeatures: subgroupSizeControl computeFullSubgroups),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PIPELINE_CREATION_CACHE_CONTROL_FEATURES => {
                si!(p, VkPhysicalDevicePipelineCreationCacheControlFeatures: pipelineCreationCacheControl)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGELESS_FRAMEBUFFER_FEATURES => si!(p, VkPhysicalDeviceImagelessFramebufferFeatures: imagelessFramebuffer),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SEPARATE_DEPTH_STENCIL_LAYOUTS_FEATURES => {
                si!(p, VkPhysicalDeviceSeparateDepthStencilLayoutsFeatures: separateDepthStencilLayouts)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES => si!(p, VkPhysicalDeviceDynamicRenderingFeatures: dynamicRendering),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PRIVATE_DATA_FEATURES => si!(p, VkPhysicalDevicePrivateDataFeatures: privateData),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_ROBUSTNESS_FEATURES => si!(p, VkPhysicalDeviceImageRobustnessFeatures: robustImageAccess),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_FEATURES_EXT => {
                si!(p, VkPhysicalDeviceRobustness2FeaturesEXT: robustBufferAccess2 robustImageAccess2 nullDescriptor)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTENDED_DYNAMIC_STATE_FEATURES_EXT => si!(p, VkPhysicalDeviceExtendedDynamicStateFeaturesEXT: extendedDynamicState),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTENDED_DYNAMIC_STATE_2_FEATURES_EXT => {
                si!(p, VkPhysicalDeviceExtendedDynamicState2FeaturesEXT: extendedDynamicState2 extendedDynamicState2LogicOp)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTENDED_DYNAMIC_STATE_3_FEATURES_EXT => {
                si!(p, VkPhysicalDeviceExtendedDynamicState3FeaturesEXT:
                    extendedDynamicState3DepthClampEnable extendedDynamicState3DepthClipEnable extendedDynamicState3DepthClipNegativeOneToOne
                    extendedDynamicState3PolygonMode extendedDynamicState3ProvokingVertexMode extendedDynamicState3LineRasterizationMode
                    extendedDynamicState3LineStippleEnable extendedDynamicState3RasterizationSamples extendedDynamicState3SampleMask
                    extendedDynamicState3AlphaToCoverageEnable extendedDynamicState3AlphaToOneEnable extendedDynamicState3LogicOpEnable
                    extendedDynamicState3ColorBlendEnable extendedDynamicState3ColorBlendEquation extendedDynamicState3ColorWriteMask)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_CUSTOM_BORDER_COLOR_FEATURES_EXT => {
                si!(p, VkPhysicalDeviceCustomBorderColorFeaturesEXT: customBorderColors customBorderColorWithoutFormat)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_BORDER_COLOR_SWIZZLE_FEATURES_EXT => {
                si!(p, VkPhysicalDeviceBorderColorSwizzleFeaturesEXT: borderColorSwizzle borderColorSwizzleFromImage)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DEPTH_CLIP_ENABLE_FEATURES_EXT => si!(p, VkPhysicalDeviceDepthClipEnableFeaturesEXT: depthClipEnable),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DEPTH_CLIP_CONTROL_FEATURES_EXT => si!(p, VkPhysicalDeviceDepthClipControlFeaturesEXT: depthClipControl),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROVOKING_VERTEX_FEATURES_EXT => si!(p, VkPhysicalDeviceProvokingVertexFeaturesEXT: provokingVertexLast transformFeedbackPreservesProvokingVertex),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TRANSFORM_FEEDBACK_FEATURES_EXT => si!(p, VkPhysicalDeviceTransformFeedbackFeaturesEXT: transformFeedback geometryStreams),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PRIMITIVES_GENERATED_QUERY_FEATURES_EXT => {
                si!(p, VkPhysicalDevicePrimitivesGeneratedQueryFeaturesEXT: primitivesGeneratedQuery primitivesGeneratedQueryWithRasterizerDiscard primitivesGeneratedQueryWithNonZeroStreams)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_CONDITIONAL_RENDERING_FEATURES_EXT => si!(p, VkPhysicalDeviceConditionalRenderingFeaturesEXT: conditionalRendering),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_FEATURES_EXT => {
                si!(p, VkPhysicalDeviceLineRasterizationFeaturesEXT: rectangularLines bresenhamLines smoothLines stippledRectangularLines stippledBresenhamLines stippledSmoothLines)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_INDEX_TYPE_UINT8_FEATURES_EXT => si!(p, VkPhysicalDeviceIndexTypeUint8FeaturesEXT: indexTypeUint8),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VERTEX_ATTRIBUTE_DIVISOR_FEATURES_EXT => {
                si!(p, VkPhysicalDeviceVertexAttributeDivisorFeaturesEXT: vertexAttributeInstanceRateDivisor vertexAttributeInstanceRateZeroDivisor)
            }
            // Dove sta un'immagine non dipende da che cosa se ne fa.
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_UNIFIED_IMAGE_LAYOUTS_FEATURES_KHR => si!(p, VkPhysicalDeviceUnifiedImageLayoutsFeaturesKHR: unifiedImageLayouts),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_4444_FORMATS_FEATURES_EXT => si!(p, VkPhysicalDevice4444FormatsFeaturesEXT: formatA4R4G4B4 formatA4B4G4R4),
            _ => {}
        }
    }
}

/// Il lato più lungo di un'immagine.
pub const LATO: u32 = 16384;
/// Quanti campioni può avere un pixel.
pub const CAMPIONI: VkSampleCountFlags = VK_SAMPLE_COUNT_1_BIT | VK_SAMPLE_COUNT_2_BIT | VK_SAMPLE_COUNT_4_BIT | VK_SAMPLE_COUNT_8_BIT;
const FASI: u32 = VK_SHADER_STAGE_ALL_GRAPHICS | VK_SHADER_STAGE_COMPUTE_BIT;
pub unsafe extern "system" fn vkGetPhysicalDeviceProperties(s: VkPhysicalDevice, p: *mut VkPhysicalDeviceProperties) {
    p.write_bytes(0, 1);
    let p = &mut *p;
    (p.apiVersion, p.driverVersion, p.vendorID, p.deviceID, p.deviceType) = (VERSIONE, 1, MARCA, MODELLO, VK_PHYSICAL_DEVICE_TYPE_CPU);
    p.deviceName = nome("Lanterna");
    p.pipelineCacheUUID = std::mem::transmute::<[u32; 4], [u8; 16]>(IMPRONTA);
    let (memoria, molti, lato) = (di::<Scheda>(s as u64).memoria, 1 << 20, LATO);
    p.limits = VkPhysicalDeviceLimits {
        maxImageDimension1D: lato,
        maxImageDimension2D: lato,
        maxImageDimension3D: 2048,
        maxImageDimensionCube: lato,
        maxImageArrayLayers: 2048,
        maxTexelBufferElements: 1 << 27,
        maxUniformBufferRange: 1 << 16,
        maxStorageBufferRange: (memoria - 1) as u32,
        maxPushConstantsSize: COSTANTI,
        maxMemoryAllocationCount: 4096,
        maxSamplerAllocationCount: 1 << 16,
        bufferImageGranularity: 1,
        maxBoundDescriptorSets: GRUPPI,
        maxPerStageDescriptorSamplers: molti,
        maxPerStageDescriptorUniformBuffers: molti,
        maxPerStageDescriptorStorageBuffers: molti,
        maxPerStageDescriptorSampledImages: molti,
        maxPerStageDescriptorStorageImages: molti,
        maxPerStageDescriptorInputAttachments: 8,
        maxPerStageResources: molti,
        maxDescriptorSetSamplers: molti,
        maxDescriptorSetUniformBuffers: molti,
        maxDescriptorSetUniformBuffersDynamic: MOBILI / 2,
        maxDescriptorSetStorageBuffers: molti,
        maxDescriptorSetStorageBuffersDynamic: MOBILI / 2,
        maxDescriptorSetSampledImages: molti,
        maxDescriptorSetStorageImages: molti,
        maxDescriptorSetInputAttachments: 8,
        maxVertexInputAttributes: 32,
        maxVertexInputBindings: 32,
        maxVertexInputAttributeOffset: 2047,
        maxVertexInputBindingStride: 4096,
        maxVertexOutputComponents: 128,
        maxGeometryShaderInvocations: 32,
        maxGeometryInputComponents: 128,
        maxGeometryOutputComponents: 128,
        maxGeometryOutputVertices: 256,
        maxGeometryTotalOutputComponents: 1024,
        maxFragmentInputComponents: 128,
        maxFragmentOutputAttachments: 8,
        maxFragmentDualSrcAttachments: 1,
        maxFragmentCombinedOutputResources: molti,
        maxComputeSharedMemorySize: haiku_gpu::GROUP * 4,
        maxComputeWorkGroupCount: [65535; 3],
        maxComputeWorkGroupInvocations: haiku_gpu::BLOCK,
        maxComputeWorkGroupSize: [haiku_gpu::BLOCK; 3],
        subPixelPrecisionBits: 8,
        subTexelPrecisionBits: 8,
        mipmapPrecisionBits: 8,
        maxDrawIndexedIndexValue: !0,
        maxDrawIndirectCount: !0,
        maxSamplerLodBias: 16.0,
        maxSamplerAnisotropy: 16.0,
        maxViewports: RIQUADRI as u32,
        maxViewportDimensions: [lato; 2],
        viewportBoundsRange: [-32768.0, 32767.0],
        viewportSubPixelBits: 8,
        minMemoryMapAlignment: PAGINA as usize,
        minTexelBufferOffsetAlignment: 16,
        minUniformBufferOffsetAlignment: 16,
        minStorageBufferOffsetAlignment: 16,
        minTexelOffset: -8,
        maxTexelOffset: 7,
        minTexelGatherOffset: -8,
        maxTexelGatherOffset: 7,
        minInterpolationOffset: -0.5,
        maxInterpolationOffset: 0.4375,
        subPixelInterpolationOffsetBits: 4,
        maxFramebufferWidth: lato,
        maxFramebufferHeight: lato,
        maxFramebufferLayers: 2048,
        framebufferColorSampleCounts: CAMPIONI,
        framebufferDepthSampleCounts: CAMPIONI,
        framebufferStencilSampleCounts: CAMPIONI,
        framebufferNoAttachmentsSampleCounts: CAMPIONI,
        maxColorAttachments: 8,
        sampledImageColorSampleCounts: CAMPIONI,
        sampledImageIntegerSampleCounts: CAMPIONI,
        sampledImageDepthSampleCounts: CAMPIONI,
        sampledImageStencilSampleCounts: CAMPIONI,
        storageImageSampleCounts: VK_SAMPLE_COUNT_1_BIT,
        maxSampleMaskWords: 1,
        timestampComputeAndGraphics: VK_TRUE,
        timestampPeriod: 1.0,
        maxClipDistances: 8,
        maxCullDistances: 8,
        maxCombinedClipAndCullDistances: 8,
        discreteQueuePriorities: 2,
        pointSizeRange: [1.0, h3d::programmi::GROSSO],
        lineWidthRange: [1.0, 64.0],
        pointSizeGranularity: 1.0 / 128.0,
        lineWidthGranularity: 1.0 / 128.0,
        // Una linea è un rettangolo, comunque sia girata.
        strictLines: VK_TRUE,
        standardSampleLocations: VK_TRUE,
        optimalBufferCopyOffsetAlignment: 4,
        optimalBufferCopyRowPitchAlignment: 4,
        nonCoherentAtomSize: 64,
        ..p.limits
    };
}
pub unsafe extern "system" fn vkGetPhysicalDeviceProperties2(s: VkPhysicalDevice, q: *mut VkPhysicalDeviceProperties2) {
    vkGetPhysicalDeviceProperties(s, &mut (*q).properties);
    for p in catena((*q).pNext.cast_const()) {
        match (*p).sType {
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ID_PROPERTIES => {
                let i = pulita::<VkPhysicalDeviceIDProperties>(p);
                (i.deviceUUID, i.driverUUID) = ((*q).properties.pipelineCacheUUID, (*q).properties.pipelineCacheUUID);
                i.deviceNodeMask = 1;
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_PROPERTIES => {
                let i = pulita::<VkPhysicalDeviceSubgroupProperties>(p);
                (i.subgroupSize, i.supportedStages, i.supportedOperations) = (1, FASI, VK_SUBGROUP_FEATURE_BASIC_BIT);
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_POINT_CLIPPING_PROPERTIES => {
                pulita::<VkPhysicalDevicePointClippingProperties>(p).pointClippingBehavior = VK_POINT_CLIPPING_BEHAVIOR_USER_CLIP_PLANES_ONLY
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MULTIVIEW_PROPERTIES => {
                let i = pulita::<VkPhysicalDeviceMultiviewProperties>(p);
                (i.maxMultiviewViewCount, i.maxMultiviewInstanceIndex) = (6, (1 << 27) - 1);
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROTECTED_MEMORY_PROPERTIES => _ = pulita::<VkPhysicalDeviceProtectedMemoryProperties>(p),
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_3_PROPERTIES => {
                let i = pulita::<VkPhysicalDeviceMaintenance3Properties>(p);
                (i.maxPerSetDescriptors, i.maxMemoryAllocationSize) = (1 << 20, di::<Scheda>(s as u64).memoria / 2);
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_4_PROPERTIES => {
                pulita::<VkPhysicalDeviceMaintenance4Properties>(p).maxBufferSize = di::<Scheda>(s as u64).memoria / 2;
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_5_PROPERTIES_KHR => {
                si!(p, VkPhysicalDeviceMaintenance5PropertiesKHR: earlyFragmentMultisampleCoverageAfterSampleCounting earlyFragmentSampleMaskTestBeforeSampleCounting depthStencilSwizzleOneSupport polygonModePointSize)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_6_PROPERTIES_KHR => {
                pulita::<VkPhysicalDeviceMaintenance6PropertiesKHR>(p).maxCombinedImageSamplerDescriptorCount = 1;
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FLOAT_CONTROLS_PROPERTIES => {
                let i = pulita::<VkPhysicalDeviceFloatControlsProperties>(p);
                (i.denormBehaviorIndependence, i.roundingModeIndependence) = (VK_SHADER_FLOAT_CONTROLS_INDEPENDENCE_NONE, VK_SHADER_FLOAT_CONTROLS_INDEPENDENCE_NONE);
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_SIZE_CONTROL_PROPERTIES => {
                let i = pulita::<VkPhysicalDeviceSubgroupSizeControlProperties>(p);
                (i.minSubgroupSize, i.maxSubgroupSize, i.maxComputeWorkgroupSubgroups) = (1, 1, haiku_gpu::BLOCK);
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TIMELINE_SEMAPHORE_PROPERTIES => {
                pulita::<VkPhysicalDeviceTimelineSemaphoreProperties>(p).maxTimelineSemaphoreValueDifference = !0 >> 1;
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DRIVER_PROPERTIES => {
                let i = pulita::<VkPhysicalDeviceDriverProperties>(p);
                (i.driverName, i.driverInfo) = (nome("Lanterna"), nome(concat!("HaikuOS ", env!("CARGO_PKG_VERSION"))));
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DEPTH_STENCIL_RESOLVE_PROPERTIES => {
                let i = pulita::<VkPhysicalDeviceDepthStencilResolveProperties>(p);
                (i.supportedDepthResolveModes, i.supportedStencilResolveModes) = (VK_RESOLVE_MODE_SAMPLE_ZERO_BIT, VK_RESOLVE_MODE_SAMPLE_ZERO_BIT);
                (i.independentResolveNone, i.independentResolve) = (VK_TRUE, VK_TRUE);
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PUSH_DESCRIPTOR_PROPERTIES_KHR => pulita::<VkPhysicalDevicePushDescriptorPropertiesKHR>(p).maxPushDescriptors = 32,
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_PROPERTIES_EXT => {
                let i = pulita::<VkPhysicalDeviceRobustness2PropertiesEXT>(p);
                (i.robustStorageBufferAccessSizeAlignment, i.robustUniformBufferAccessSizeAlignment) = (1, 1);
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_CUSTOM_BORDER_COLOR_PROPERTIES_EXT => {
                pulita::<VkPhysicalDeviceCustomBorderColorPropertiesEXT>(p).maxCustomBorderColorSamplers = 1 << 16;
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTENDED_DYNAMIC_STATE_3_PROPERTIES_EXT => {
                si!(p, VkPhysicalDeviceExtendedDynamicState3PropertiesEXT: dynamicPrimitiveTopologyUnrestricted)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROVOKING_VERTEX_PROPERTIES_EXT => {
                si!(p, VkPhysicalDeviceProvokingVertexPropertiesEXT: provokingVertexModePerPipeline transformFeedbackPreservesTriangleFanProvokingVertex)
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TRANSFORM_FEEDBACK_PROPERTIES_EXT => {
                let i = pulita::<VkPhysicalDeviceTransformFeedbackPropertiesEXT>(p);
                (i.maxTransformFeedbackStreams, i.maxTransformFeedbackBuffers) = (h3d::programmi::SALVATE as u32, h3d::programmi::SALVATE as u32);
                i.maxTransformFeedbackBufferSize = di::<Scheda>(s as u64).memoria / 2;
                (i.maxTransformFeedbackStreamDataSize, i.maxTransformFeedbackBufferDataSize, i.maxTransformFeedbackBufferDataStride) = (512, 512, 2048);
                (i.transformFeedbackQueries, i.transformFeedbackDraw, i.transformFeedbackRasterizationStreamSelect) = (VK_TRUE, VK_TRUE, VK_TRUE);
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_PROPERTIES_EXT => {
                pulita::<VkPhysicalDeviceLineRasterizationPropertiesEXT>(p).lineSubPixelPrecisionBits = 8;
            }
            VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VERTEX_ATTRIBUTE_DIVISOR_PROPERTIES_EXT => {
                pulita::<VkPhysicalDeviceVertexAttributeDivisorPropertiesEXT>(p).maxVertexAttribDivisor = !0;
            }
            _ => {}
        }
    }
}
pub unsafe extern "system" fn vkGetPhysicalDeviceMemoryProperties(s: VkPhysicalDevice, p: *mut VkPhysicalDeviceMemoryProperties) {
    p.write_bytes(0, 1);
    let p = &mut *p;
    (p.memoryTypeCount, p.memoryHeapCount) = (1, 1);
    p.memoryTypes[0].propertyFlags = VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT | VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT | VK_MEMORY_PROPERTY_HOST_CACHED_BIT;
    p.memoryHeaps[0] = VkMemoryHeap { size: di::<Scheda>(s as u64).memoria, flags: VK_MEMORY_HEAP_DEVICE_LOCAL_BIT };
}
pub unsafe extern "system" fn vkGetPhysicalDeviceMemoryProperties2(s: VkPhysicalDevice, p: *mut VkPhysicalDeviceMemoryProperties2) {
    vkGetPhysicalDeviceMemoryProperties(s, &mut (*p).memoryProperties);
}
const CODA: VkQueueFamilyProperties = VkQueueFamilyProperties {
    queueFlags: VK_QUEUE_GRAPHICS_BIT | VK_QUEUE_COMPUTE_BIT | VK_QUEUE_TRANSFER_BIT,
    queueCount: 1,
    timestampValidBits: 64,
    minImageTransferGranularity: VkExtent3D { width: 1, height: 1, depth: 1 },
};
pub unsafe extern "system" fn vkGetPhysicalDeviceQueueFamilyProperties(_: VkPhysicalDevice, n: *mut u32, p: *mut VkQueueFamilyProperties) {
    elenca(&[CODA], n, p);
}
pub unsafe extern "system" fn vkGetPhysicalDeviceQueueFamilyProperties2(_: VkPhysicalDevice, n: *mut u32, p: *mut VkQueueFamilyProperties2) {
    elenca_con(1, n, p, |_, q| q.queueFamilyProperties = CODA);
}
pub unsafe extern "system" fn vkGetPhysicalDeviceSparseImageFormatProperties(_: VkPhysicalDevice, _: VkFormat, _: VkImageType, _: VkSampleCountFlagBits, _: VkImageUsageFlags, _: VkImageTiling, n: *mut u32, _: *mut VkSparseImageFormatProperties) {
    *n = 0;
}
pub unsafe extern "system" fn vkGetPhysicalDeviceSparseImageFormatProperties2(_: VkPhysicalDevice, _: *const VkPhysicalDeviceSparseImageFormatInfo2, n: *mut u32, _: *mut VkSparseImageFormatProperties2) {
    *n = 0;
}
// Niente si passa ad altri processi.
pub unsafe extern "system" fn vkGetPhysicalDeviceExternalBufferProperties(_: VkPhysicalDevice, _: *const VkPhysicalDeviceExternalBufferInfo, p: *mut VkExternalBufferProperties) {
    pulita::<VkExternalBufferProperties>(p.cast());
}
pub unsafe extern "system" fn vkGetPhysicalDeviceExternalFenceProperties(_: VkPhysicalDevice, _: *const VkPhysicalDeviceExternalFenceInfo, p: *mut VkExternalFenceProperties) {
    pulita::<VkExternalFenceProperties>(p.cast());
}
pub unsafe extern "system" fn vkGetPhysicalDeviceExternalSemaphoreProperties(_: VkPhysicalDevice, _: *const VkPhysicalDeviceExternalSemaphoreInfo, p: *mut VkExternalSemaphoreProperties) {
    pulita::<VkExternalSemaphoreProperties>(p.cast());
}

// ---- Il dispositivo.

#[repr(C)]
pub struct Dispositivo {
    caricatore: usize,
    pub gpu: Processore,
    /// Tutta la memoria dell'app: come la vede la scheda, e come la vede il processore.
    pub tutta: Mem,
    pub lunga: u64,
    pub pagine: Pagine,
    pub spazio: Mutex<Box<Space<8192>>>,
    pub cassetti: Mutex<Cassetti>,
    /// I programmi nostri già tradotti: copie, pulizie, ingrandimenti.
    pub interni: Mutex<BTreeMap<Interno, Pipe>>,
    pub motore: Mutex<Motore>,
    pub coda: Coda,
    filo: Option<std::thread::JoinHandle<()>>,
    /// L'app vuole che chi va fuori da un buffer non tocchi niente.
    pub robusta: bool,
    /// Il posto di un'immagine che non c'è.
    pub nulla: u32,
}
unsafe impl Sync for Dispositivo {}

pub unsafe extern "system" fn vkCreateDevice(s: VkPhysicalDevice, i: *const VkDeviceCreateInfo, _: Ali, d: *mut VkDevice) -> VkResult {
    let i = &*i;
    let attaccate = attaccata::<VkPhysicalDeviceFeatures2>(i.pNext, VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2).map(|f| f.features);
    let vuoti = attaccata::<VkPhysicalDeviceRobustness2FeaturesEXT>(i.pNext, VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_FEATURES_EXT);
    let robusta = i.pEnabledFeatures.as_ref().copied().or(attaccate).is_some_and(|f| f.robustBufferAccess != 0) || vuoti.is_some_and(|f| f.nullDescriptor != 0);
    // Se tutta non si può, si prova con meno.
    let mut lunga = di::<Scheda>(s as u64).memoria;
    let pagine = loop {
        match Pagine::nuove(lunga as usize) {
            Some(p) => break p,
            None if lunga > 64 << 20 => lunga = lunga / 2 / PAGINA * PAGINA,
            None => return VK_ERROR_OUT_OF_HOST_MEMORY,
        }
    };
    let mut gpu = Processore::nuovo();
    let Ok(tutta) = gpu.import(&[Part { addr: pagine.0 as usize, len: lunga as usize }]) else { return VK_ERROR_INITIALIZATION_FAILED };
    let mut spazio = Box::new(Space::new(lunga));
    // La prima pagina resta vuota: lì porta un descrittore mai scritto.
    spazio.alloc(PAGINA, PAGINA);
    let v = nuovo(Dispositivo { caricatore: CARICATORE, gpu, tutta, lunga, pagine, spazio: Mutex::new(spazio), cassetti: Mutex::default(), interni: Mutex::default(), motore: Mutex::default(), coda: Coda::default(), filo: None, robusta, nulla: 0 });
    let Some(nulla) = di::<Dispositivo>(v).niente() else { return VK_ERROR_OUT_OF_DEVICE_MEMORY };
    di::<Dispositivo>(v).nulla = nulla;
    let filo = std::thread::Builder::new().name("hvk coda".into()).spawn(move || {
        let d = &*(v as *const Dispositivo);
        d.coda.gira(d);
    });
    let Ok(filo) = filo else { return VK_ERROR_OUT_OF_HOST_MEMORY };
    di::<Dispositivo>(v).filo = Some(filo);
    *d = v as VkDevice;
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyDevice(d: VkDevice, _: Ali) {
    if !d.is_null() {
        let v = di::<Dispositivo>(d as u64);
        v.coda.fine();
        _ = v.filo.take().map(|f| f.join());
        butta::<Dispositivo>(d as u64);
    }
}
/// Un posto dove l'app attacca un numero suo a ogni oggetto.
type Posto = Mutex<BTreeMap<(VkObjectType, u64), u64>>;
pub unsafe extern "system" fn vkCreatePrivateDataSlot(_: VkDevice, _: *const VkPrivateDataSlotCreateInfo, _: Ali, p: *mut VkPrivateDataSlot) -> VkResult {
    *p = nuovo(Posto::default());
    VK_SUCCESS
}
pub unsafe extern "system" fn vkDestroyPrivateDataSlot(_: VkDevice, p: VkPrivateDataSlot, _: Ali) {
    butta::<Posto>(p);
}
pub unsafe extern "system" fn vkSetPrivateData(_: VkDevice, tipo: VkObjectType, chi: u64, p: VkPrivateDataSlot, v: u64) -> VkResult {
    di::<Posto>(p).lock().unwrap().insert((tipo, chi), v);
    VK_SUCCESS
}
pub unsafe extern "system" fn vkGetPrivateData(_: VkDevice, tipo: VkObjectType, chi: u64, p: VkPrivateDataSlot, v: *mut u64) {
    *v = di::<Posto>(p).lock().unwrap().get(&(tipo, chi)).copied().unwrap_or(0);
}
pub unsafe extern "system" fn vkGetPhysicalDeviceToolProperties(_: VkPhysicalDevice, n: *mut u32, _: *mut VkPhysicalDeviceToolProperties) -> VkResult {
    *n = 0;
    VK_SUCCESS
}
pub unsafe extern "system" fn vkGetDeviceQueue(d: VkDevice, _: u32, _: u32, q: *mut VkQueue) {
    *q = &raw mut di::<Dispositivo>(d as u64).coda as VkQueue;
}
pub unsafe extern "system" fn vkGetDeviceQueue2(d: VkDevice, _: *const VkDeviceQueueInfo2, q: *mut VkQueue) {
    vkGetDeviceQueue(d, 0, 0, q);
}
pub unsafe extern "system" fn vkGetDeviceGroupPeerMemoryFeatures(_: VkDevice, _: u32, _: u32, _: u32, f: *mut VkPeerMemoryFeatureFlags) {
    *f = VK_PEER_MEMORY_FEATURE_COPY_SRC_BIT | VK_PEER_MEMORY_FEATURE_COPY_DST_BIT | VK_PEER_MEMORY_FEATURE_GENERIC_SRC_BIT | VK_PEER_MEMORY_FEATURE_GENERIC_DST_BIT;
}

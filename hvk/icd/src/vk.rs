//! Generato da `vk.py` dal registro pubblico di Vulkan (vk.xml, Khronos Group, Apache-2.0 OR MIT): solo ciò che questi sorgenti usano.
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unused_imports)]
use std::ffi::{c_char, c_ulong, c_void};

pub const VK_DESCRIPTOR_TYPE_STORAGE_BUFFER: i32 = 7;
pub const VK_DESCRIPTOR_TYPE_STORAGE_BUFFER_DYNAMIC: i32 = 9;
pub const VK_DESCRIPTOR_TYPE_STORAGE_TEXEL_BUFFER: i32 = 5;
pub const VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER: i32 = 6;
pub const VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC: i32 = 8;
pub const VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER: i32 = 4;
pub const VK_ERROR_FORMAT_NOT_SUPPORTED: i32 = -11;
pub const VK_ERROR_INITIALIZATION_FAILED: i32 = -3;
pub const VK_ERROR_OUT_OF_DEVICE_MEMORY: i32 = -2;
pub const VK_ERROR_OUT_OF_HOST_MEMORY: i32 = -1;
pub const VK_ERROR_OUT_OF_POOL_MEMORY: i32 = -1000069000;
pub const VK_ERROR_UNKNOWN: i32 = -13;
pub const VK_EVENT_RESET: i32 = 4;
pub const VK_EVENT_SET: i32 = 3;
pub const VK_FALSE: u32 = 0;
pub const VK_FENCE_CREATE_SIGNALED_BIT: u32 = 1 << 0;
pub const VK_INCOMPLETE: i32 = 5;
pub const VK_LUID_SIZE: u32 = 8;
pub const VK_MAX_DESCRIPTION_SIZE: u32 = 256;
pub const VK_MAX_DEVICE_GROUP_SIZE: u32 = 32;
pub const VK_MAX_EXTENSION_NAME_SIZE: u32 = 256;
pub const VK_MAX_MEMORY_HEAPS: u32 = 16;
pub const VK_MAX_MEMORY_TYPES: u32 = 32;
pub const VK_MAX_PHYSICAL_DEVICE_NAME_SIZE: u32 = 256;
pub const VK_MEMORY_HEAP_DEVICE_LOCAL_BIT: u32 = 1 << 0;
pub const VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT: u32 = 1 << 0;
pub const VK_MEMORY_PROPERTY_HOST_CACHED_BIT: u32 = 1 << 3;
pub const VK_MEMORY_PROPERTY_HOST_COHERENT_BIT: u32 = 1 << 2;
pub const VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT: u32 = 1 << 1;
pub const VK_NOT_READY: i32 = 1;
pub const VK_PEER_MEMORY_FEATURE_COPY_DST_BIT: u32 = 1 << 1;
pub const VK_PEER_MEMORY_FEATURE_COPY_SRC_BIT: u32 = 1 << 0;
pub const VK_PEER_MEMORY_FEATURE_GENERIC_DST_BIT: u32 = 1 << 3;
pub const VK_PEER_MEMORY_FEATURE_GENERIC_SRC_BIT: u32 = 1 << 2;
pub const VK_PHYSICAL_DEVICE_TYPE_CPU: i32 = 4;
pub const VK_POINT_CLIPPING_BEHAVIOR_USER_CLIP_PLANES_ONLY: i32 = 1;
pub const VK_QUERY_RESULT_64_BIT: u32 = 1 << 0;
pub const VK_QUERY_RESULT_PARTIAL_BIT: u32 = 1 << 3;
pub const VK_QUERY_RESULT_WAIT_BIT: u32 = 1 << 1;
pub const VK_QUERY_RESULT_WITH_AVAILABILITY_BIT: u32 = 1 << 2;
pub const VK_QUEUE_COMPUTE_BIT: u32 = 1 << 1;
pub const VK_QUEUE_GRAPHICS_BIT: u32 = 1 << 0;
pub const VK_QUEUE_TRANSFER_BIT: u32 = 1 << 2;
pub const VK_SAMPLE_COUNT_1_BIT: u32 = 1 << 0;
pub const VK_SEMAPHORE_TYPE_TIMELINE: i32 = 1;
pub const VK_SEMAPHORE_WAIT_ANY_BIT: u32 = 1 << 0;
pub const VK_SHADER_STAGE_ALL_GRAPHICS: u32 = 0x0000001F;
pub const VK_SHADER_STAGE_COMPUTE_BIT: u32 = 1 << 5;
pub const VK_STRUCTURE_TYPE_MEMORY_DEDICATED_REQUIREMENTS: i32 = 1000127000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_16BIT_STORAGE_FEATURES: i32 = 1000083000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2: i32 = 1000059000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_HOST_QUERY_RESET_FEATURES: i32 = 1000261000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ID_PROPERTIES: i32 = 1000071004;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_3_PROPERTIES: i32 = 1000168000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_4_FEATURES: i32 = 1000413000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_4_PROPERTIES: i32 = 1000413001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MULTIVIEW_FEATURES: i32 = 1000053001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MULTIVIEW_PROPERTIES: i32 = 1000053002;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_POINT_CLIPPING_PROPERTIES: i32 = 1000117000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROTECTED_MEMORY_FEATURES: i32 = 1000145001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROTECTED_MEMORY_PROPERTIES: i32 = 1000145002;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SAMPLER_YCBCR_CONVERSION_FEATURES: i32 = 1000156004;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SCALAR_BLOCK_LAYOUT_FEATURES: i32 = 1000221000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_DRAW_PARAMETERS_FEATURES: i32 = 1000063000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_PROPERTIES: i32 = 1000094000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SYNCHRONIZATION_2_FEATURES: i32 = 1000314007;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TIMELINE_SEMAPHORE_FEATURES: i32 = 1000207000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TIMELINE_SEMAPHORE_PROPERTIES: i32 = 1000207001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_UNIFORM_BUFFER_STANDARD_LAYOUT_FEATURES: i32 = 1000253000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VARIABLE_POINTERS_FEATURES: i32 = 1000120000;
pub const VK_STRUCTURE_TYPE_SEMAPHORE_TYPE_CREATE_INFO: i32 = 1000207002;
pub const VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO: i32 = 16;
pub const VK_STRUCTURE_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO: i32 = 1000207003;
pub const VK_SUBGROUP_FEATURE_BASIC_BIT: u32 = 1 << 0;
pub const VK_SUCCESS: i32 = 0;
pub const VK_TIMEOUT: i32 = 2;
pub const VK_TRUE: u32 = 1;
pub const VK_UUID_SIZE: u32 = 16;
pub const VK_WHOLE_SIZE: u64 = !0;
pub type PFN_vkAllocationFunction = Option<unsafe extern "system" fn()>;
pub type PFN_vkFreeFunction = Option<unsafe extern "system" fn()>;
pub type PFN_vkInternalAllocationNotification = Option<unsafe extern "system" fn()>;
pub type PFN_vkInternalFreeNotification = Option<unsafe extern "system" fn()>;
pub type PFN_vkReallocationFunction = Option<unsafe extern "system" fn()>;
pub type PFN_vkVoidFunction = Option<unsafe extern "system" fn()>;
pub type VkAccessFlags = VkFlags;
pub type VkAccessFlags2 = VkFlags64;
pub type VkBool32 = u32;
pub type VkBuffer = u64;
pub type VkBufferCreateFlags = VkFlags;
pub type VkBufferUsageFlags = VkFlags;
pub type VkBufferView = u64;
pub type VkCommandBuffer = *mut c_void;
pub type VkCommandBufferLevel = i32;
pub type VkCommandBufferResetFlags = VkFlags;
pub type VkCommandBufferUsageFlags = VkFlags;
pub type VkCommandPool = u64;
pub type VkCommandPoolCreateFlags = VkFlags;
pub type VkCommandPoolResetFlags = VkFlags;
pub type VkCommandPoolTrimFlags = VkFlags;
pub type VkDependencyFlags = VkFlags;
pub type VkDescriptorPool = u64;
pub type VkDescriptorPoolCreateFlags = VkFlags;
pub type VkDescriptorPoolResetFlags = VkFlags;
pub type VkDescriptorSet = u64;
pub type VkDescriptorSetLayout = u64;
pub type VkDescriptorSetLayoutCreateFlags = VkFlags;
pub type VkDescriptorType = i32;
pub type VkDescriptorUpdateTemplate = u64;
pub type VkDescriptorUpdateTemplateCreateFlags = VkFlags;
pub type VkDescriptorUpdateTemplateType = i32;
pub type VkDevice = *mut c_void;
pub type VkDeviceAddress = u64;
pub type VkDeviceCreateFlags = VkFlags;
pub type VkDeviceMemory = u64;
pub type VkDeviceQueueCreateFlags = VkFlags;
pub type VkDeviceSize = u64;
pub type VkEvent = u64;
pub type VkEventCreateFlags = VkFlags;
pub type VkExternalFenceFeatureFlags = VkFlags;
pub type VkExternalFenceHandleTypeFlagBits = u32;
pub type VkExternalFenceHandleTypeFlags = VkFlags;
pub type VkExternalMemoryFeatureFlags = VkFlags;
pub type VkExternalMemoryHandleTypeFlagBits = u32;
pub type VkExternalMemoryHandleTypeFlags = VkFlags;
pub type VkExternalSemaphoreFeatureFlags = VkFlags;
pub type VkExternalSemaphoreHandleTypeFlagBits = u32;
pub type VkExternalSemaphoreHandleTypeFlags = VkFlags;
pub type VkFence = u64;
pub type VkFenceCreateFlags = VkFlags;
pub type VkFlags = u32;
pub type VkFlags64 = u64;
pub type VkFormat = i32;
pub type VkFormatFeatureFlags = VkFlags;
pub type VkFramebuffer = u64;
pub type VkImage = u64;
pub type VkImageAspectFlags = VkFlags;
pub type VkImageCreateFlags = VkFlags;
pub type VkImageLayout = i32;
pub type VkImageTiling = i32;
pub type VkImageType = i32;
pub type VkImageUsageFlags = VkFlags;
pub type VkImageView = u64;
pub type VkInstance = *mut c_void;
pub type VkInstanceCreateFlags = VkFlags;
pub type VkMemoryHeapFlags = VkFlags;
pub type VkMemoryMapFlags = VkFlags;
pub type VkMemoryPropertyFlags = VkFlags;
pub type VkPeerMemoryFeatureFlags = VkFlags;
pub type VkPhysicalDevice = *mut c_void;
pub type VkPhysicalDeviceType = i32;
pub type VkPipeline = u64;
pub type VkPipelineBindPoint = i32;
pub type VkPipelineCache = u64;
pub type VkPipelineCacheCreateFlags = VkFlags;
pub type VkPipelineCreateFlags = VkFlags;
pub type VkPipelineLayout = u64;
pub type VkPipelineLayoutCreateFlags = VkFlags;
pub type VkPipelineShaderStageCreateFlags = VkFlags;
pub type VkPipelineStageFlagBits = u32;
pub type VkPipelineStageFlags = VkFlags;
pub type VkPipelineStageFlags2 = VkFlags64;
pub type VkPointClippingBehavior = i32;
pub type VkQueryControlFlags = VkFlags;
pub type VkQueryPipelineStatisticFlags = VkFlags;
pub type VkQueryPool = u64;
pub type VkQueryPoolCreateFlags = VkFlags;
pub type VkQueryResultFlags = VkFlags;
pub type VkQueryType = i32;
pub type VkQueue = *mut c_void;
pub type VkQueueFlags = VkFlags;
pub type VkRenderPass = u64;
pub type VkResult = i32;
pub type VkSampleCountFlagBits = u32;
pub type VkSampleCountFlags = VkFlags;
pub type VkSampler = u64;
pub type VkSemaphore = u64;
pub type VkSemaphoreCreateFlags = VkFlags;
pub type VkSemaphoreType = i32;
pub type VkSemaphoreWaitFlags = VkFlags;
pub type VkShaderModule = u64;
pub type VkShaderModuleCreateFlags = VkFlags;
pub type VkShaderStageFlagBits = u32;
pub type VkShaderStageFlags = VkFlags;
pub type VkSharingMode = i32;
pub type VkSparseImageFormatFlags = VkFlags;
pub type VkStructureType = i32;
pub type VkSubgroupFeatureFlags = VkFlags;
pub type VkSubmitFlags = VkFlags;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkAllocationCallbacks { pub pUserData: *mut c_void, pub pfnAllocation: PFN_vkAllocationFunction, pub pfnReallocation: PFN_vkReallocationFunction, pub pfnFree: PFN_vkFreeFunction, pub pfnInternalAllocation: PFN_vkInternalAllocationNotification, pub pfnInternalFree: PFN_vkInternalFreeNotification }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkApplicationInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub pApplicationName: *const c_char, pub applicationVersion: u32, pub pEngineName: *const c_char, pub engineVersion: u32, pub apiVersion: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBaseOutStructure { pub sType: VkStructureType, pub pNext: *mut VkBaseOutStructure }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBindBufferMemoryInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub buffer: VkBuffer, pub memory: VkDeviceMemory, pub memoryOffset: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBufferCopy { pub srcOffset: VkDeviceSize, pub dstOffset: VkDeviceSize, pub size: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBufferCopy2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcOffset: VkDeviceSize, pub dstOffset: VkDeviceSize, pub size: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBufferCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkBufferCreateFlags, pub size: VkDeviceSize, pub usage: VkBufferUsageFlags, pub sharingMode: VkSharingMode, pub queueFamilyIndexCount: u32, pub pQueueFamilyIndices: *const u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBufferDeviceAddressInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub buffer: VkBuffer }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBufferMemoryBarrier { pub sType: VkStructureType, pub pNext: *const c_void, pub srcAccessMask: VkAccessFlags, pub dstAccessMask: VkAccessFlags, pub srcQueueFamilyIndex: u32, pub dstQueueFamilyIndex: u32, pub buffer: VkBuffer, pub offset: VkDeviceSize, pub size: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBufferMemoryBarrier2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcStageMask: VkPipelineStageFlags2, pub srcAccessMask: VkAccessFlags2, pub dstStageMask: VkPipelineStageFlags2, pub dstAccessMask: VkAccessFlags2, pub srcQueueFamilyIndex: u32, pub dstQueueFamilyIndex: u32, pub buffer: VkBuffer, pub offset: VkDeviceSize, pub size: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBufferMemoryRequirementsInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub buffer: VkBuffer }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCommandBufferAllocateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub commandPool: VkCommandPool, pub level: VkCommandBufferLevel, pub commandBufferCount: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCommandBufferBeginInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkCommandBufferUsageFlags, pub pInheritanceInfo: *const VkCommandBufferInheritanceInfo }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCommandBufferInheritanceInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub renderPass: VkRenderPass, pub subpass: u32, pub framebuffer: VkFramebuffer, pub occlusionQueryEnable: VkBool32, pub queryFlags: VkQueryControlFlags, pub pipelineStatistics: VkQueryPipelineStatisticFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCommandBufferSubmitInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub commandBuffer: VkCommandBuffer, pub deviceMask: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCommandPoolCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkCommandPoolCreateFlags, pub queueFamilyIndex: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkComputePipelineCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineCreateFlags, pub stage: VkPipelineShaderStageCreateInfo, pub layout: VkPipelineLayout, pub basePipelineHandle: VkPipeline, pub basePipelineIndex: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCopyBufferInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcBuffer: VkBuffer, pub dstBuffer: VkBuffer, pub regionCount: u32, pub pRegions: *const VkBufferCopy2 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCopyDescriptorSet { pub sType: VkStructureType, pub pNext: *const c_void, pub srcSet: VkDescriptorSet, pub srcBinding: u32, pub srcArrayElement: u32, pub dstSet: VkDescriptorSet, pub dstBinding: u32, pub dstArrayElement: u32, pub descriptorCount: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDependencyInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub dependencyFlags: VkDependencyFlags, pub memoryBarrierCount: u32, pub pMemoryBarriers: *const VkMemoryBarrier2, pub bufferMemoryBarrierCount: u32, pub pBufferMemoryBarriers: *const VkBufferMemoryBarrier2, pub imageMemoryBarrierCount: u32, pub pImageMemoryBarriers: *const VkImageMemoryBarrier2 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDescriptorBufferInfo { pub buffer: VkBuffer, pub offset: VkDeviceSize, pub range: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDescriptorImageInfo { pub sampler: VkSampler, pub imageView: VkImageView, pub imageLayout: VkImageLayout }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDescriptorPoolCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkDescriptorPoolCreateFlags, pub maxSets: u32, pub poolSizeCount: u32, pub pPoolSizes: *const VkDescriptorPoolSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDescriptorPoolSize { pub type_: VkDescriptorType, pub descriptorCount: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDescriptorSetAllocateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub descriptorPool: VkDescriptorPool, pub descriptorSetCount: u32, pub pSetLayouts: *const VkDescriptorSetLayout }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDescriptorSetLayoutBinding { pub binding: u32, pub descriptorType: VkDescriptorType, pub descriptorCount: u32, pub stageFlags: VkShaderStageFlags, pub pImmutableSamplers: *const VkSampler }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDescriptorSetLayoutCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkDescriptorSetLayoutCreateFlags, pub bindingCount: u32, pub pBindings: *const VkDescriptorSetLayoutBinding }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDescriptorSetLayoutSupport { pub sType: VkStructureType, pub pNext: *mut c_void, pub supported: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDescriptorUpdateTemplateCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkDescriptorUpdateTemplateCreateFlags, pub descriptorUpdateEntryCount: u32, pub pDescriptorUpdateEntries: *const VkDescriptorUpdateTemplateEntry, pub templateType: VkDescriptorUpdateTemplateType, pub descriptorSetLayout: VkDescriptorSetLayout, pub pipelineBindPoint: VkPipelineBindPoint, pub pipelineLayout: VkPipelineLayout, pub set: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDescriptorUpdateTemplateEntry { pub dstBinding: u32, pub dstArrayElement: u32, pub descriptorCount: u32, pub descriptorType: VkDescriptorType, pub offset: usize, pub stride: usize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDeviceBufferMemoryRequirements { pub sType: VkStructureType, pub pNext: *const c_void, pub pCreateInfo: *const VkBufferCreateInfo }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDeviceCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkDeviceCreateFlags, pub queueCreateInfoCount: u32, pub pQueueCreateInfos: *const VkDeviceQueueCreateInfo, pub enabledLayerCount: u32, pub ppEnabledLayerNames: *const *const c_char, pub enabledExtensionCount: u32, pub ppEnabledExtensionNames: *const *const c_char, pub pEnabledFeatures: *const VkPhysicalDeviceFeatures }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDeviceMemoryOpaqueCaptureAddressInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub memory: VkDeviceMemory }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDeviceQueueCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkDeviceQueueCreateFlags, pub queueFamilyIndex: u32, pub queueCount: u32, pub pQueuePriorities: *const f32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDeviceQueueInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkDeviceQueueCreateFlags, pub queueFamilyIndex: u32, pub queueIndex: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkEventCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkEventCreateFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkExtensionProperties { pub extensionName: [c_char; VK_MAX_EXTENSION_NAME_SIZE as usize], pub specVersion: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkExtent3D { pub width: u32, pub height: u32, pub depth: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkExternalBufferProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub externalMemoryProperties: VkExternalMemoryProperties }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkExternalFenceProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub exportFromImportedHandleTypes: VkExternalFenceHandleTypeFlags, pub compatibleHandleTypes: VkExternalFenceHandleTypeFlags, pub externalFenceFeatures: VkExternalFenceFeatureFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkExternalMemoryProperties { pub externalMemoryFeatures: VkExternalMemoryFeatureFlags, pub exportFromImportedHandleTypes: VkExternalMemoryHandleTypeFlags, pub compatibleHandleTypes: VkExternalMemoryHandleTypeFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkExternalSemaphoreProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub exportFromImportedHandleTypes: VkExternalSemaphoreHandleTypeFlags, pub compatibleHandleTypes: VkExternalSemaphoreHandleTypeFlags, pub externalSemaphoreFeatures: VkExternalSemaphoreFeatureFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkFenceCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkFenceCreateFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkFormatProperties { pub linearTilingFeatures: VkFormatFeatureFlags, pub optimalTilingFeatures: VkFormatFeatureFlags, pub bufferFeatures: VkFormatFeatureFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkFormatProperties2 { pub sType: VkStructureType, pub pNext: *mut c_void, pub formatProperties: VkFormatProperties }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageFormatProperties { pub maxExtent: VkExtent3D, pub maxMipLevels: u32, pub maxArrayLayers: u32, pub sampleCounts: VkSampleCountFlags, pub maxResourceSize: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageFormatProperties2 { pub sType: VkStructureType, pub pNext: *mut c_void, pub imageFormatProperties: VkImageFormatProperties }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageMemoryBarrier { pub sType: VkStructureType, pub pNext: *const c_void, pub srcAccessMask: VkAccessFlags, pub dstAccessMask: VkAccessFlags, pub oldLayout: VkImageLayout, pub newLayout: VkImageLayout, pub srcQueueFamilyIndex: u32, pub dstQueueFamilyIndex: u32, pub image: VkImage, pub subresourceRange: VkImageSubresourceRange }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageMemoryBarrier2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcStageMask: VkPipelineStageFlags2, pub srcAccessMask: VkAccessFlags2, pub dstStageMask: VkPipelineStageFlags2, pub dstAccessMask: VkAccessFlags2, pub oldLayout: VkImageLayout, pub newLayout: VkImageLayout, pub srcQueueFamilyIndex: u32, pub dstQueueFamilyIndex: u32, pub image: VkImage, pub subresourceRange: VkImageSubresourceRange }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageSubresourceRange { pub aspectMask: VkImageAspectFlags, pub baseMipLevel: u32, pub levelCount: u32, pub baseArrayLayer: u32, pub layerCount: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkInstanceCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkInstanceCreateFlags, pub pApplicationInfo: *const VkApplicationInfo, pub enabledLayerCount: u32, pub ppEnabledLayerNames: *const *const c_char, pub enabledExtensionCount: u32, pub ppEnabledExtensionNames: *const *const c_char }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkLayerProperties { pub layerName: [c_char; VK_MAX_EXTENSION_NAME_SIZE as usize], pub specVersion: u32, pub implementationVersion: u32, pub description: [c_char; VK_MAX_DESCRIPTION_SIZE as usize] }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkMappedMemoryRange { pub sType: VkStructureType, pub pNext: *const c_void, pub memory: VkDeviceMemory, pub offset: VkDeviceSize, pub size: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkMemoryAllocateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub allocationSize: VkDeviceSize, pub memoryTypeIndex: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkMemoryBarrier { pub sType: VkStructureType, pub pNext: *const c_void, pub srcAccessMask: VkAccessFlags, pub dstAccessMask: VkAccessFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkMemoryBarrier2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcStageMask: VkPipelineStageFlags2, pub srcAccessMask: VkAccessFlags2, pub dstStageMask: VkPipelineStageFlags2, pub dstAccessMask: VkAccessFlags2 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkMemoryDedicatedRequirements { pub sType: VkStructureType, pub pNext: *mut c_void, pub prefersDedicatedAllocation: VkBool32, pub requiresDedicatedAllocation: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkMemoryHeap { pub size: VkDeviceSize, pub flags: VkMemoryHeapFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkMemoryRequirements { pub size: VkDeviceSize, pub alignment: VkDeviceSize, pub memoryTypeBits: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkMemoryRequirements2 { pub sType: VkStructureType, pub pNext: *mut c_void, pub memoryRequirements: VkMemoryRequirements }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkMemoryType { pub propertyFlags: VkMemoryPropertyFlags, pub heapIndex: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDevice16BitStorageFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub storageBuffer16BitAccess: VkBool32, pub uniformAndStorageBuffer16BitAccess: VkBool32, pub storagePushConstant16: VkBool32, pub storageInputOutput16: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceExternalBufferInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkBufferCreateFlags, pub usage: VkBufferUsageFlags, pub handleType: VkExternalMemoryHandleTypeFlagBits }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceExternalFenceInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub handleType: VkExternalFenceHandleTypeFlagBits }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceExternalSemaphoreInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub handleType: VkExternalSemaphoreHandleTypeFlagBits }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceFeatures { pub robustBufferAccess: VkBool32, pub fullDrawIndexUint32: VkBool32, pub imageCubeArray: VkBool32, pub independentBlend: VkBool32, pub geometryShader: VkBool32, pub tessellationShader: VkBool32, pub sampleRateShading: VkBool32, pub dualSrcBlend: VkBool32, pub logicOp: VkBool32, pub multiDrawIndirect: VkBool32, pub drawIndirectFirstInstance: VkBool32, pub depthClamp: VkBool32, pub depthBiasClamp: VkBool32, pub fillModeNonSolid: VkBool32, pub depthBounds: VkBool32, pub wideLines: VkBool32, pub largePoints: VkBool32, pub alphaToOne: VkBool32, pub multiViewport: VkBool32, pub samplerAnisotropy: VkBool32, pub textureCompressionETC2: VkBool32, pub textureCompressionASTC_LDR: VkBool32, pub textureCompressionBC: VkBool32, pub occlusionQueryPrecise: VkBool32, pub pipelineStatisticsQuery: VkBool32, pub vertexPipelineStoresAndAtomics: VkBool32, pub fragmentStoresAndAtomics: VkBool32, pub shaderTessellationAndGeometryPointSize: VkBool32, pub shaderImageGatherExtended: VkBool32, pub shaderStorageImageExtendedFormats: VkBool32, pub shaderStorageImageMultisample: VkBool32, pub shaderStorageImageReadWithoutFormat: VkBool32, pub shaderStorageImageWriteWithoutFormat: VkBool32, pub shaderUniformBufferArrayDynamicIndexing: VkBool32, pub shaderSampledImageArrayDynamicIndexing: VkBool32, pub shaderStorageBufferArrayDynamicIndexing: VkBool32, pub shaderStorageImageArrayDynamicIndexing: VkBool32, pub shaderClipDistance: VkBool32, pub shaderCullDistance: VkBool32, pub shaderFloat64: VkBool32, pub shaderInt64: VkBool32, pub shaderInt16: VkBool32, pub shaderResourceResidency: VkBool32, pub shaderResourceMinLod: VkBool32, pub sparseBinding: VkBool32, pub sparseResidencyBuffer: VkBool32, pub sparseResidencyImage2D: VkBool32, pub sparseResidencyImage3D: VkBool32, pub sparseResidency2Samples: VkBool32, pub sparseResidency4Samples: VkBool32, pub sparseResidency8Samples: VkBool32, pub sparseResidency16Samples: VkBool32, pub sparseResidencyAliased: VkBool32, pub variableMultisampleRate: VkBool32, pub inheritedQueries: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceFeatures2 { pub sType: VkStructureType, pub pNext: *mut c_void, pub features: VkPhysicalDeviceFeatures }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceGroupProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub physicalDeviceCount: u32, pub physicalDevices: [VkPhysicalDevice; VK_MAX_DEVICE_GROUP_SIZE as usize], pub subsetAllocation: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceHostQueryResetFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub hostQueryReset: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceIDProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub deviceUUID: [u8; VK_UUID_SIZE as usize], pub driverUUID: [u8; VK_UUID_SIZE as usize], pub deviceLUID: [u8; VK_LUID_SIZE as usize], pub deviceNodeMask: u32, pub deviceLUIDValid: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceImageFormatInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub format: VkFormat, pub type_: VkImageType, pub tiling: VkImageTiling, pub usage: VkImageUsageFlags, pub flags: VkImageCreateFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceLimits { pub maxImageDimension1D: u32, pub maxImageDimension2D: u32, pub maxImageDimension3D: u32, pub maxImageDimensionCube: u32, pub maxImageArrayLayers: u32, pub maxTexelBufferElements: u32, pub maxUniformBufferRange: u32, pub maxStorageBufferRange: u32, pub maxPushConstantsSize: u32, pub maxMemoryAllocationCount: u32, pub maxSamplerAllocationCount: u32, pub bufferImageGranularity: VkDeviceSize, pub sparseAddressSpaceSize: VkDeviceSize, pub maxBoundDescriptorSets: u32, pub maxPerStageDescriptorSamplers: u32, pub maxPerStageDescriptorUniformBuffers: u32, pub maxPerStageDescriptorStorageBuffers: u32, pub maxPerStageDescriptorSampledImages: u32, pub maxPerStageDescriptorStorageImages: u32, pub maxPerStageDescriptorInputAttachments: u32, pub maxPerStageResources: u32, pub maxDescriptorSetSamplers: u32, pub maxDescriptorSetUniformBuffers: u32, pub maxDescriptorSetUniformBuffersDynamic: u32, pub maxDescriptorSetStorageBuffers: u32, pub maxDescriptorSetStorageBuffersDynamic: u32, pub maxDescriptorSetSampledImages: u32, pub maxDescriptorSetStorageImages: u32, pub maxDescriptorSetInputAttachments: u32, pub maxVertexInputAttributes: u32, pub maxVertexInputBindings: u32, pub maxVertexInputAttributeOffset: u32, pub maxVertexInputBindingStride: u32, pub maxVertexOutputComponents: u32, pub maxTessellationGenerationLevel: u32, pub maxTessellationPatchSize: u32, pub maxTessellationControlPerVertexInputComponents: u32, pub maxTessellationControlPerVertexOutputComponents: u32, pub maxTessellationControlPerPatchOutputComponents: u32, pub maxTessellationControlTotalOutputComponents: u32, pub maxTessellationEvaluationInputComponents: u32, pub maxTessellationEvaluationOutputComponents: u32, pub maxGeometryShaderInvocations: u32, pub maxGeometryInputComponents: u32, pub maxGeometryOutputComponents: u32, pub maxGeometryOutputVertices: u32, pub maxGeometryTotalOutputComponents: u32, pub maxFragmentInputComponents: u32, pub maxFragmentOutputAttachments: u32, pub maxFragmentDualSrcAttachments: u32, pub maxFragmentCombinedOutputResources: u32, pub maxComputeSharedMemorySize: u32, pub maxComputeWorkGroupCount: [u32; 3], pub maxComputeWorkGroupInvocations: u32, pub maxComputeWorkGroupSize: [u32; 3], pub subPixelPrecisionBits: u32, pub subTexelPrecisionBits: u32, pub mipmapPrecisionBits: u32, pub maxDrawIndexedIndexValue: u32, pub maxDrawIndirectCount: u32, pub maxSamplerLodBias: f32, pub maxSamplerAnisotropy: f32, pub maxViewports: u32, pub maxViewportDimensions: [u32; 2], pub viewportBoundsRange: [f32; 2], pub viewportSubPixelBits: u32, pub minMemoryMapAlignment: usize, pub minTexelBufferOffsetAlignment: VkDeviceSize, pub minUniformBufferOffsetAlignment: VkDeviceSize, pub minStorageBufferOffsetAlignment: VkDeviceSize, pub minTexelOffset: i32, pub maxTexelOffset: u32, pub minTexelGatherOffset: i32, pub maxTexelGatherOffset: u32, pub minInterpolationOffset: f32, pub maxInterpolationOffset: f32, pub subPixelInterpolationOffsetBits: u32, pub maxFramebufferWidth: u32, pub maxFramebufferHeight: u32, pub maxFramebufferLayers: u32, pub framebufferColorSampleCounts: VkSampleCountFlags, pub framebufferDepthSampleCounts: VkSampleCountFlags, pub framebufferStencilSampleCounts: VkSampleCountFlags, pub framebufferNoAttachmentsSampleCounts: VkSampleCountFlags, pub maxColorAttachments: u32, pub sampledImageColorSampleCounts: VkSampleCountFlags, pub sampledImageIntegerSampleCounts: VkSampleCountFlags, pub sampledImageDepthSampleCounts: VkSampleCountFlags, pub sampledImageStencilSampleCounts: VkSampleCountFlags, pub storageImageSampleCounts: VkSampleCountFlags, pub maxSampleMaskWords: u32, pub timestampComputeAndGraphics: VkBool32, pub timestampPeriod: f32, pub maxClipDistances: u32, pub maxCullDistances: u32, pub maxCombinedClipAndCullDistances: u32, pub discreteQueuePriorities: u32, pub pointSizeRange: [f32; 2], pub lineWidthRange: [f32; 2], pub pointSizeGranularity: f32, pub lineWidthGranularity: f32, pub strictLines: VkBool32, pub standardSampleLocations: VkBool32, pub optimalBufferCopyOffsetAlignment: VkDeviceSize, pub optimalBufferCopyRowPitchAlignment: VkDeviceSize, pub nonCoherentAtomSize: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceMaintenance3Properties { pub sType: VkStructureType, pub pNext: *mut c_void, pub maxPerSetDescriptors: u32, pub maxMemoryAllocationSize: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceMaintenance4Features { pub sType: VkStructureType, pub pNext: *mut c_void, pub maintenance4: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceMaintenance4Properties { pub sType: VkStructureType, pub pNext: *mut c_void, pub maxBufferSize: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceMemoryProperties { pub memoryTypeCount: u32, pub memoryTypes: [VkMemoryType; VK_MAX_MEMORY_TYPES as usize], pub memoryHeapCount: u32, pub memoryHeaps: [VkMemoryHeap; VK_MAX_MEMORY_HEAPS as usize] }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceMemoryProperties2 { pub sType: VkStructureType, pub pNext: *mut c_void, pub memoryProperties: VkPhysicalDeviceMemoryProperties }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceMultiviewFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub multiview: VkBool32, pub multiviewGeometryShader: VkBool32, pub multiviewTessellationShader: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceMultiviewProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub maxMultiviewViewCount: u32, pub maxMultiviewInstanceIndex: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDevicePointClippingProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub pointClippingBehavior: VkPointClippingBehavior }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceProperties { pub apiVersion: u32, pub driverVersion: u32, pub vendorID: u32, pub deviceID: u32, pub deviceType: VkPhysicalDeviceType, pub deviceName: [c_char; VK_MAX_PHYSICAL_DEVICE_NAME_SIZE as usize], pub pipelineCacheUUID: [u8; VK_UUID_SIZE as usize], pub limits: VkPhysicalDeviceLimits, pub sparseProperties: VkPhysicalDeviceSparseProperties }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceProperties2 { pub sType: VkStructureType, pub pNext: *mut c_void, pub properties: VkPhysicalDeviceProperties }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceProtectedMemoryFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub protectedMemory: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceProtectedMemoryProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub protectedNoFault: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceSamplerYcbcrConversionFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub samplerYcbcrConversion: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceScalarBlockLayoutFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub scalarBlockLayout: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceShaderDrawParametersFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub shaderDrawParameters: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceSparseImageFormatInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub format: VkFormat, pub type_: VkImageType, pub samples: VkSampleCountFlagBits, pub usage: VkImageUsageFlags, pub tiling: VkImageTiling }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceSparseProperties { pub residencyStandard2DBlockShape: VkBool32, pub residencyStandard2DMultisampleBlockShape: VkBool32, pub residencyStandard3DBlockShape: VkBool32, pub residencyAlignedMipSize: VkBool32, pub residencyNonResidentStrict: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceSubgroupProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub subgroupSize: u32, pub supportedStages: VkShaderStageFlags, pub supportedOperations: VkSubgroupFeatureFlags, pub quadOperationsInAllStages: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceSynchronization2Features { pub sType: VkStructureType, pub pNext: *mut c_void, pub synchronization2: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceTimelineSemaphoreFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub timelineSemaphore: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceTimelineSemaphoreProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub maxTimelineSemaphoreValueDifference: u64 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceUniformBufferStandardLayoutFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub uniformBufferStandardLayout: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceVariablePointersFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub variablePointersStorageBuffer: VkBool32, pub variablePointers: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineCacheCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineCacheCreateFlags, pub initialDataSize: usize, pub pInitialData: *const c_void }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineLayoutCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineLayoutCreateFlags, pub setLayoutCount: u32, pub pSetLayouts: *const VkDescriptorSetLayout, pub pushConstantRangeCount: u32, pub pPushConstantRanges: *const VkPushConstantRange }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineShaderStageCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineShaderStageCreateFlags, pub stage: VkShaderStageFlagBits, pub module: VkShaderModule, pub pName: *const c_char, pub pSpecializationInfo: *const VkSpecializationInfo }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPushConstantRange { pub stageFlags: VkShaderStageFlags, pub offset: u32, pub size: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkQueryPoolCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkQueryPoolCreateFlags, pub queryType: VkQueryType, pub queryCount: u32, pub pipelineStatistics: VkQueryPipelineStatisticFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkQueueFamilyProperties { pub queueFlags: VkQueueFlags, pub queueCount: u32, pub timestampValidBits: u32, pub minImageTransferGranularity: VkExtent3D }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkQueueFamilyProperties2 { pub sType: VkStructureType, pub pNext: *mut c_void, pub queueFamilyProperties: VkQueueFamilyProperties }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSemaphoreCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkSemaphoreCreateFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSemaphoreSignalInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub semaphore: VkSemaphore, pub value: u64 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSemaphoreSubmitInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub semaphore: VkSemaphore, pub value: u64, pub stageMask: VkPipelineStageFlags2, pub deviceIndex: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSemaphoreTypeCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub semaphoreType: VkSemaphoreType, pub initialValue: u64 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSemaphoreWaitInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkSemaphoreWaitFlags, pub semaphoreCount: u32, pub pSemaphores: *const VkSemaphore, pub pValues: *const u64 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkShaderModuleCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkShaderModuleCreateFlags, pub codeSize: usize, pub pCode: *const u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSparseImageFormatProperties { pub aspectMask: VkImageAspectFlags, pub imageGranularity: VkExtent3D, pub flags: VkSparseImageFormatFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSparseImageFormatProperties2 { pub sType: VkStructureType, pub pNext: *mut c_void, pub properties: VkSparseImageFormatProperties }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSpecializationInfo { pub mapEntryCount: u32, pub pMapEntries: *const VkSpecializationMapEntry, pub dataSize: usize, pub pData: *const c_void }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSpecializationMapEntry { pub constantID: u32, pub offset: u32, pub size: usize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubmitInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub waitSemaphoreCount: u32, pub pWaitSemaphores: *const VkSemaphore, pub pWaitDstStageMask: *const VkPipelineStageFlags, pub commandBufferCount: u32, pub pCommandBuffers: *const VkCommandBuffer, pub signalSemaphoreCount: u32, pub pSignalSemaphores: *const VkSemaphore }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubmitInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkSubmitFlags, pub waitSemaphoreInfoCount: u32, pub pWaitSemaphoreInfos: *const VkSemaphoreSubmitInfo, pub commandBufferInfoCount: u32, pub pCommandBufferInfos: *const VkCommandBufferSubmitInfo, pub signalSemaphoreInfoCount: u32, pub pSignalSemaphoreInfos: *const VkSemaphoreSubmitInfo }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkTimelineSemaphoreSubmitInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub waitSemaphoreValueCount: u32, pub pWaitSemaphoreValues: *const u64, pub signalSemaphoreValueCount: u32, pub pSignalSemaphoreValues: *const u64 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkWriteDescriptorSet { pub sType: VkStructureType, pub pNext: *const c_void, pub dstSet: VkDescriptorSet, pub dstBinding: u32, pub dstArrayElement: u32, pub descriptorCount: u32, pub descriptorType: VkDescriptorType, pub pImageInfo: *const VkDescriptorImageInfo, pub pBufferInfo: *const VkDescriptorBufferInfo, pub pTexelBufferView: *const VkBufferView }
pub type PFN_vkAllocateCommandBuffers = unsafe extern "system" fn(device: VkDevice, pAllocateInfo: *const VkCommandBufferAllocateInfo, pCommandBuffers: *mut VkCommandBuffer) -> VkResult;
pub type PFN_vkAllocateDescriptorSets = unsafe extern "system" fn(device: VkDevice, pAllocateInfo: *const VkDescriptorSetAllocateInfo, pDescriptorSets: *mut VkDescriptorSet) -> VkResult;
pub type PFN_vkAllocateMemory = unsafe extern "system" fn(device: VkDevice, pAllocateInfo: *const VkMemoryAllocateInfo, pAllocator: *const VkAllocationCallbacks, pMemory: *mut VkDeviceMemory) -> VkResult;
pub type PFN_vkBeginCommandBuffer = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pBeginInfo: *const VkCommandBufferBeginInfo) -> VkResult;
pub type PFN_vkBindBufferMemory = unsafe extern "system" fn(device: VkDevice, buffer: VkBuffer, memory: VkDeviceMemory, memoryOffset: VkDeviceSize) -> VkResult;
pub type PFN_vkBindBufferMemory2 = unsafe extern "system" fn(device: VkDevice, bindInfoCount: u32, pBindInfos: *const VkBindBufferMemoryInfo) -> VkResult;
pub type PFN_vkCmdBindDescriptorSets = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pipelineBindPoint: VkPipelineBindPoint, layout: VkPipelineLayout, firstSet: u32, descriptorSetCount: u32, pDescriptorSets: *const VkDescriptorSet, dynamicOffsetCount: u32, pDynamicOffsets: *const u32);
pub type PFN_vkCmdBindPipeline = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pipelineBindPoint: VkPipelineBindPoint, pipeline: VkPipeline);
pub type PFN_vkCmdCopyBuffer = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, srcBuffer: VkBuffer, dstBuffer: VkBuffer, regionCount: u32, pRegions: *const VkBufferCopy);
pub type PFN_vkCmdCopyBuffer2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pCopyBufferInfo: *const VkCopyBufferInfo2);
pub type PFN_vkCmdCopyQueryPoolResults = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, queryPool: VkQueryPool, firstQuery: u32, queryCount: u32, dstBuffer: VkBuffer, dstOffset: VkDeviceSize, stride: VkDeviceSize, flags: VkQueryResultFlags);
pub type PFN_vkCmdDispatch = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, groupCountX: u32, groupCountY: u32, groupCountZ: u32);
pub type PFN_vkCmdDispatchBase = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, baseGroupX: u32, baseGroupY: u32, baseGroupZ: u32, groupCountX: u32, groupCountY: u32, groupCountZ: u32);
pub type PFN_vkCmdDispatchIndirect = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, buffer: VkBuffer, offset: VkDeviceSize);
pub type PFN_vkCmdExecuteCommands = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, commandBufferCount: u32, pCommandBuffers: *const VkCommandBuffer);
pub type PFN_vkCmdFillBuffer = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, dstBuffer: VkBuffer, dstOffset: VkDeviceSize, size: VkDeviceSize, data: u32);
pub type PFN_vkCmdPipelineBarrier = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, srcStageMask: VkPipelineStageFlags, dstStageMask: VkPipelineStageFlags, dependencyFlags: VkDependencyFlags, memoryBarrierCount: u32, pMemoryBarriers: *const VkMemoryBarrier, bufferMemoryBarrierCount: u32, pBufferMemoryBarriers: *const VkBufferMemoryBarrier, imageMemoryBarrierCount: u32, pImageMemoryBarriers: *const VkImageMemoryBarrier);
pub type PFN_vkCmdPipelineBarrier2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pDependencyInfo: *const VkDependencyInfo);
pub type PFN_vkCmdPushConstants = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, layout: VkPipelineLayout, stageFlags: VkShaderStageFlags, offset: u32, size: u32, pValues: *const c_void);
pub type PFN_vkCmdResetEvent = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, event: VkEvent, stageMask: VkPipelineStageFlags);
pub type PFN_vkCmdResetEvent2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, event: VkEvent, stageMask: VkPipelineStageFlags2);
pub type PFN_vkCmdResetQueryPool = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, queryPool: VkQueryPool, firstQuery: u32, queryCount: u32);
pub type PFN_vkCmdSetEvent = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, event: VkEvent, stageMask: VkPipelineStageFlags);
pub type PFN_vkCmdSetEvent2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, event: VkEvent, pDependencyInfo: *const VkDependencyInfo);
pub type PFN_vkCmdUpdateBuffer = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, dstBuffer: VkBuffer, dstOffset: VkDeviceSize, dataSize: VkDeviceSize, pData: *const c_void);
pub type PFN_vkCmdWaitEvents = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, eventCount: u32, pEvents: *const VkEvent, srcStageMask: VkPipelineStageFlags, dstStageMask: VkPipelineStageFlags, memoryBarrierCount: u32, pMemoryBarriers: *const VkMemoryBarrier, bufferMemoryBarrierCount: u32, pBufferMemoryBarriers: *const VkBufferMemoryBarrier, imageMemoryBarrierCount: u32, pImageMemoryBarriers: *const VkImageMemoryBarrier);
pub type PFN_vkCmdWaitEvents2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, eventCount: u32, pEvents: *const VkEvent, pDependencyInfos: *const VkDependencyInfo);
pub type PFN_vkCmdWriteTimestamp = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pipelineStage: VkPipelineStageFlagBits, queryPool: VkQueryPool, query: u32);
pub type PFN_vkCmdWriteTimestamp2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, stage: VkPipelineStageFlags2, queryPool: VkQueryPool, query: u32);
pub type PFN_vkCreateBuffer = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkBufferCreateInfo, pAllocator: *const VkAllocationCallbacks, pBuffer: *mut VkBuffer) -> VkResult;
pub type PFN_vkCreateCommandPool = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkCommandPoolCreateInfo, pAllocator: *const VkAllocationCallbacks, pCommandPool: *mut VkCommandPool) -> VkResult;
pub type PFN_vkCreateComputePipelines = unsafe extern "system" fn(device: VkDevice, pipelineCache: VkPipelineCache, createInfoCount: u32, pCreateInfos: *const VkComputePipelineCreateInfo, pAllocator: *const VkAllocationCallbacks, pPipelines: *mut VkPipeline) -> VkResult;
pub type PFN_vkCreateDescriptorPool = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkDescriptorPoolCreateInfo, pAllocator: *const VkAllocationCallbacks, pDescriptorPool: *mut VkDescriptorPool) -> VkResult;
pub type PFN_vkCreateDescriptorSetLayout = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkDescriptorSetLayoutCreateInfo, pAllocator: *const VkAllocationCallbacks, pSetLayout: *mut VkDescriptorSetLayout) -> VkResult;
pub type PFN_vkCreateDescriptorUpdateTemplate = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkDescriptorUpdateTemplateCreateInfo, pAllocator: *const VkAllocationCallbacks, pDescriptorUpdateTemplate: *mut VkDescriptorUpdateTemplate) -> VkResult;
pub type PFN_vkCreateDevice = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pCreateInfo: *const VkDeviceCreateInfo, pAllocator: *const VkAllocationCallbacks, pDevice: *mut VkDevice) -> VkResult;
pub type PFN_vkCreateEvent = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkEventCreateInfo, pAllocator: *const VkAllocationCallbacks, pEvent: *mut VkEvent) -> VkResult;
pub type PFN_vkCreateFence = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkFenceCreateInfo, pAllocator: *const VkAllocationCallbacks, pFence: *mut VkFence) -> VkResult;
pub type PFN_vkCreateInstance = unsafe extern "system" fn(pCreateInfo: *const VkInstanceCreateInfo, pAllocator: *const VkAllocationCallbacks, pInstance: *mut VkInstance) -> VkResult;
pub type PFN_vkCreatePipelineCache = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkPipelineCacheCreateInfo, pAllocator: *const VkAllocationCallbacks, pPipelineCache: *mut VkPipelineCache) -> VkResult;
pub type PFN_vkCreatePipelineLayout = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkPipelineLayoutCreateInfo, pAllocator: *const VkAllocationCallbacks, pPipelineLayout: *mut VkPipelineLayout) -> VkResult;
pub type PFN_vkCreateQueryPool = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkQueryPoolCreateInfo, pAllocator: *const VkAllocationCallbacks, pQueryPool: *mut VkQueryPool) -> VkResult;
pub type PFN_vkCreateSemaphore = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkSemaphoreCreateInfo, pAllocator: *const VkAllocationCallbacks, pSemaphore: *mut VkSemaphore) -> VkResult;
pub type PFN_vkCreateShaderModule = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkShaderModuleCreateInfo, pAllocator: *const VkAllocationCallbacks, pShaderModule: *mut VkShaderModule) -> VkResult;
pub type PFN_vkDestroyBuffer = unsafe extern "system" fn(device: VkDevice, buffer: VkBuffer, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyCommandPool = unsafe extern "system" fn(device: VkDevice, commandPool: VkCommandPool, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyDescriptorPool = unsafe extern "system" fn(device: VkDevice, descriptorPool: VkDescriptorPool, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyDescriptorSetLayout = unsafe extern "system" fn(device: VkDevice, descriptorSetLayout: VkDescriptorSetLayout, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyDescriptorUpdateTemplate = unsafe extern "system" fn(device: VkDevice, descriptorUpdateTemplate: VkDescriptorUpdateTemplate, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyDevice = unsafe extern "system" fn(device: VkDevice, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyEvent = unsafe extern "system" fn(device: VkDevice, event: VkEvent, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyFence = unsafe extern "system" fn(device: VkDevice, fence: VkFence, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyInstance = unsafe extern "system" fn(instance: VkInstance, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyPipeline = unsafe extern "system" fn(device: VkDevice, pipeline: VkPipeline, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyPipelineCache = unsafe extern "system" fn(device: VkDevice, pipelineCache: VkPipelineCache, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyPipelineLayout = unsafe extern "system" fn(device: VkDevice, pipelineLayout: VkPipelineLayout, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyQueryPool = unsafe extern "system" fn(device: VkDevice, queryPool: VkQueryPool, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroySemaphore = unsafe extern "system" fn(device: VkDevice, semaphore: VkSemaphore, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyShaderModule = unsafe extern "system" fn(device: VkDevice, shaderModule: VkShaderModule, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDeviceWaitIdle = unsafe extern "system" fn(device: VkDevice) -> VkResult;
pub type PFN_vkEndCommandBuffer = unsafe extern "system" fn(commandBuffer: VkCommandBuffer) -> VkResult;
pub type PFN_vkEnumerateDeviceExtensionProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pLayerName: *const c_char, pPropertyCount: *mut u32, pProperties: *mut VkExtensionProperties) -> VkResult;
pub type PFN_vkEnumerateDeviceLayerProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pPropertyCount: *mut u32, pProperties: *mut VkLayerProperties) -> VkResult;
pub type PFN_vkEnumerateInstanceExtensionProperties = unsafe extern "system" fn(pLayerName: *const c_char, pPropertyCount: *mut u32, pProperties: *mut VkExtensionProperties) -> VkResult;
pub type PFN_vkEnumerateInstanceLayerProperties = unsafe extern "system" fn(pPropertyCount: *mut u32, pProperties: *mut VkLayerProperties) -> VkResult;
pub type PFN_vkEnumerateInstanceVersion = unsafe extern "system" fn(pApiVersion: *mut u32) -> VkResult;
pub type PFN_vkEnumeratePhysicalDeviceGroups = unsafe extern "system" fn(instance: VkInstance, pPhysicalDeviceGroupCount: *mut u32, pPhysicalDeviceGroupProperties: *mut VkPhysicalDeviceGroupProperties) -> VkResult;
pub type PFN_vkEnumeratePhysicalDevices = unsafe extern "system" fn(instance: VkInstance, pPhysicalDeviceCount: *mut u32, pPhysicalDevices: *mut VkPhysicalDevice) -> VkResult;
pub type PFN_vkFlushMappedMemoryRanges = unsafe extern "system" fn(device: VkDevice, memoryRangeCount: u32, pMemoryRanges: *const VkMappedMemoryRange) -> VkResult;
pub type PFN_vkFreeCommandBuffers = unsafe extern "system" fn(device: VkDevice, commandPool: VkCommandPool, commandBufferCount: u32, pCommandBuffers: *const VkCommandBuffer);
pub type PFN_vkFreeDescriptorSets = unsafe extern "system" fn(device: VkDevice, descriptorPool: VkDescriptorPool, descriptorSetCount: u32, pDescriptorSets: *const VkDescriptorSet) -> VkResult;
pub type PFN_vkFreeMemory = unsafe extern "system" fn(device: VkDevice, memory: VkDeviceMemory, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkGetBufferDeviceAddress = unsafe extern "system" fn(device: VkDevice, pInfo: *const VkBufferDeviceAddressInfo) -> VkDeviceAddress;
pub type PFN_vkGetBufferMemoryRequirements = unsafe extern "system" fn(device: VkDevice, buffer: VkBuffer, pMemoryRequirements: *mut VkMemoryRequirements);
pub type PFN_vkGetBufferMemoryRequirements2 = unsafe extern "system" fn(device: VkDevice, pInfo: *const VkBufferMemoryRequirementsInfo2, pMemoryRequirements: *mut VkMemoryRequirements2);
pub type PFN_vkGetBufferOpaqueCaptureAddress = unsafe extern "system" fn(device: VkDevice, pInfo: *const VkBufferDeviceAddressInfo) -> u64;
pub type PFN_vkGetDescriptorSetLayoutSupport = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkDescriptorSetLayoutCreateInfo, pSupport: *mut VkDescriptorSetLayoutSupport);
pub type PFN_vkGetDeviceBufferMemoryRequirements = unsafe extern "system" fn(device: VkDevice, pInfo: *const VkDeviceBufferMemoryRequirements, pMemoryRequirements: *mut VkMemoryRequirements2);
pub type PFN_vkGetDeviceGroupPeerMemoryFeatures = unsafe extern "system" fn(device: VkDevice, heapIndex: u32, localDeviceIndex: u32, remoteDeviceIndex: u32, pPeerMemoryFeatures: *mut VkPeerMemoryFeatureFlags);
pub type PFN_vkGetDeviceMemoryCommitment = unsafe extern "system" fn(device: VkDevice, memory: VkDeviceMemory, pCommittedMemoryInBytes: *mut VkDeviceSize);
pub type PFN_vkGetDeviceMemoryOpaqueCaptureAddress = unsafe extern "system" fn(device: VkDevice, pInfo: *const VkDeviceMemoryOpaqueCaptureAddressInfo) -> u64;
pub type PFN_vkGetDeviceProcAddr = unsafe extern "system" fn(device: VkDevice, pName: *const c_char) -> PFN_vkVoidFunction;
pub type PFN_vkGetDeviceQueue = unsafe extern "system" fn(device: VkDevice, queueFamilyIndex: u32, queueIndex: u32, pQueue: *mut VkQueue);
pub type PFN_vkGetDeviceQueue2 = unsafe extern "system" fn(device: VkDevice, pQueueInfo: *const VkDeviceQueueInfo2, pQueue: *mut VkQueue);
pub type PFN_vkGetEventStatus = unsafe extern "system" fn(device: VkDevice, event: VkEvent) -> VkResult;
pub type PFN_vkGetFenceStatus = unsafe extern "system" fn(device: VkDevice, fence: VkFence) -> VkResult;
pub type PFN_vkGetInstanceProcAddr = unsafe extern "system" fn(instance: VkInstance, pName: *const c_char) -> PFN_vkVoidFunction;
pub type PFN_vkGetPhysicalDeviceExternalBufferProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pExternalBufferInfo: *const VkPhysicalDeviceExternalBufferInfo, pExternalBufferProperties: *mut VkExternalBufferProperties);
pub type PFN_vkGetPhysicalDeviceExternalFenceProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pExternalFenceInfo: *const VkPhysicalDeviceExternalFenceInfo, pExternalFenceProperties: *mut VkExternalFenceProperties);
pub type PFN_vkGetPhysicalDeviceExternalSemaphoreProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pExternalSemaphoreInfo: *const VkPhysicalDeviceExternalSemaphoreInfo, pExternalSemaphoreProperties: *mut VkExternalSemaphoreProperties);
pub type PFN_vkGetPhysicalDeviceFeatures = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pFeatures: *mut VkPhysicalDeviceFeatures);
pub type PFN_vkGetPhysicalDeviceFeatures2 = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pFeatures: *mut VkPhysicalDeviceFeatures2);
pub type PFN_vkGetPhysicalDeviceFormatProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, format: VkFormat, pFormatProperties: *mut VkFormatProperties);
pub type PFN_vkGetPhysicalDeviceFormatProperties2 = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, format: VkFormat, pFormatProperties: *mut VkFormatProperties2);
pub type PFN_vkGetPhysicalDeviceImageFormatProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, format: VkFormat, type_: VkImageType, tiling: VkImageTiling, usage: VkImageUsageFlags, flags: VkImageCreateFlags, pImageFormatProperties: *mut VkImageFormatProperties) -> VkResult;
pub type PFN_vkGetPhysicalDeviceImageFormatProperties2 = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pImageFormatInfo: *const VkPhysicalDeviceImageFormatInfo2, pImageFormatProperties: *mut VkImageFormatProperties2) -> VkResult;
pub type PFN_vkGetPhysicalDeviceMemoryProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pMemoryProperties: *mut VkPhysicalDeviceMemoryProperties);
pub type PFN_vkGetPhysicalDeviceMemoryProperties2 = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pMemoryProperties: *mut VkPhysicalDeviceMemoryProperties2);
pub type PFN_vkGetPhysicalDeviceProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pProperties: *mut VkPhysicalDeviceProperties);
pub type PFN_vkGetPhysicalDeviceProperties2 = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pProperties: *mut VkPhysicalDeviceProperties2);
pub type PFN_vkGetPhysicalDeviceQueueFamilyProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pQueueFamilyPropertyCount: *mut u32, pQueueFamilyProperties: *mut VkQueueFamilyProperties);
pub type PFN_vkGetPhysicalDeviceQueueFamilyProperties2 = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pQueueFamilyPropertyCount: *mut u32, pQueueFamilyProperties: *mut VkQueueFamilyProperties2);
pub type PFN_vkGetPhysicalDeviceSparseImageFormatProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, format: VkFormat, type_: VkImageType, samples: VkSampleCountFlagBits, usage: VkImageUsageFlags, tiling: VkImageTiling, pPropertyCount: *mut u32, pProperties: *mut VkSparseImageFormatProperties);
pub type PFN_vkGetPhysicalDeviceSparseImageFormatProperties2 = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pFormatInfo: *const VkPhysicalDeviceSparseImageFormatInfo2, pPropertyCount: *mut u32, pProperties: *mut VkSparseImageFormatProperties2);
pub type PFN_vkGetPipelineCacheData = unsafe extern "system" fn(device: VkDevice, pipelineCache: VkPipelineCache, pDataSize: *mut usize, pData: *mut c_void) -> VkResult;
pub type PFN_vkGetQueryPoolResults = unsafe extern "system" fn(device: VkDevice, queryPool: VkQueryPool, firstQuery: u32, queryCount: u32, dataSize: usize, pData: *mut c_void, stride: VkDeviceSize, flags: VkQueryResultFlags) -> VkResult;
pub type PFN_vkGetSemaphoreCounterValue = unsafe extern "system" fn(device: VkDevice, semaphore: VkSemaphore, pValue: *mut u64) -> VkResult;
pub type PFN_vkInvalidateMappedMemoryRanges = unsafe extern "system" fn(device: VkDevice, memoryRangeCount: u32, pMemoryRanges: *const VkMappedMemoryRange) -> VkResult;
pub type PFN_vkMapMemory = unsafe extern "system" fn(device: VkDevice, memory: VkDeviceMemory, offset: VkDeviceSize, size: VkDeviceSize, flags: VkMemoryMapFlags, ppData: *mut *mut c_void) -> VkResult;
pub type PFN_vkMergePipelineCaches = unsafe extern "system" fn(device: VkDevice, dstCache: VkPipelineCache, srcCacheCount: u32, pSrcCaches: *const VkPipelineCache) -> VkResult;
pub type PFN_vkQueueSubmit = unsafe extern "system" fn(queue: VkQueue, submitCount: u32, pSubmits: *const VkSubmitInfo, fence: VkFence) -> VkResult;
pub type PFN_vkQueueSubmit2 = unsafe extern "system" fn(queue: VkQueue, submitCount: u32, pSubmits: *const VkSubmitInfo2, fence: VkFence) -> VkResult;
pub type PFN_vkQueueWaitIdle = unsafe extern "system" fn(queue: VkQueue) -> VkResult;
pub type PFN_vkResetCommandBuffer = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, flags: VkCommandBufferResetFlags) -> VkResult;
pub type PFN_vkResetCommandPool = unsafe extern "system" fn(device: VkDevice, commandPool: VkCommandPool, flags: VkCommandPoolResetFlags) -> VkResult;
pub type PFN_vkResetDescriptorPool = unsafe extern "system" fn(device: VkDevice, descriptorPool: VkDescriptorPool, flags: VkDescriptorPoolResetFlags) -> VkResult;
pub type PFN_vkResetEvent = unsafe extern "system" fn(device: VkDevice, event: VkEvent) -> VkResult;
pub type PFN_vkResetFences = unsafe extern "system" fn(device: VkDevice, fenceCount: u32, pFences: *const VkFence) -> VkResult;
pub type PFN_vkResetQueryPool = unsafe extern "system" fn(device: VkDevice, queryPool: VkQueryPool, firstQuery: u32, queryCount: u32);
pub type PFN_vkSetEvent = unsafe extern "system" fn(device: VkDevice, event: VkEvent) -> VkResult;
pub type PFN_vkSignalSemaphore = unsafe extern "system" fn(device: VkDevice, pSignalInfo: *const VkSemaphoreSignalInfo) -> VkResult;
pub type PFN_vkTrimCommandPool = unsafe extern "system" fn(device: VkDevice, commandPool: VkCommandPool, flags: VkCommandPoolTrimFlags);
pub type PFN_vkUnmapMemory = unsafe extern "system" fn(device: VkDevice, memory: VkDeviceMemory);
pub type PFN_vkUpdateDescriptorSetWithTemplate = unsafe extern "system" fn(device: VkDevice, descriptorSet: VkDescriptorSet, descriptorUpdateTemplate: VkDescriptorUpdateTemplate, pData: *const c_void);
pub type PFN_vkUpdateDescriptorSets = unsafe extern "system" fn(device: VkDevice, descriptorWriteCount: u32, pDescriptorWrites: *const VkWriteDescriptorSet, descriptorCopyCount: u32, pDescriptorCopies: *const VkCopyDescriptorSet);
pub type PFN_vkWaitForFences = unsafe extern "system" fn(device: VkDevice, fenceCount: u32, pFences: *const VkFence, waitAll: VkBool32, timeout: u64) -> VkResult;
pub type PFN_vkWaitSemaphores = unsafe extern "system" fn(device: VkDevice, pWaitInfo: *const VkSemaphoreWaitInfo, timeout: u64) -> VkResult;
pub type Funzione = unsafe extern "system" fn();
/// Le nostre funzioni, in ordine di nome.
pub static COMANDI: &[(&str, Funzione)] = &[
    ("vkAllocateCommandBuffers", unsafe { std::mem::transmute::<PFN_vkAllocateCommandBuffers, Funzione>(crate::comandi::vkAllocateCommandBuffers) }),
    ("vkAllocateDescriptorSets", unsafe { std::mem::transmute::<PFN_vkAllocateDescriptorSets, Funzione>(crate::legami::vkAllocateDescriptorSets) }),
    ("vkAllocateMemory", unsafe { std::mem::transmute::<PFN_vkAllocateMemory, Funzione>(crate::memoria::vkAllocateMemory) }),
    ("vkBeginCommandBuffer", unsafe { std::mem::transmute::<PFN_vkBeginCommandBuffer, Funzione>(crate::comandi::vkBeginCommandBuffer) }),
    ("vkBindBufferMemory", unsafe { std::mem::transmute::<PFN_vkBindBufferMemory, Funzione>(crate::memoria::vkBindBufferMemory) }),
    ("vkBindBufferMemory2", unsafe { std::mem::transmute::<PFN_vkBindBufferMemory2, Funzione>(crate::memoria::vkBindBufferMemory2) }),
    ("vkCmdBindDescriptorSets", unsafe { std::mem::transmute::<PFN_vkCmdBindDescriptorSets, Funzione>(crate::comandi::vkCmdBindDescriptorSets) }),
    ("vkCmdBindPipeline", unsafe { std::mem::transmute::<PFN_vkCmdBindPipeline, Funzione>(crate::comandi::vkCmdBindPipeline) }),
    ("vkCmdCopyBuffer", unsafe { std::mem::transmute::<PFN_vkCmdCopyBuffer, Funzione>(crate::comandi::vkCmdCopyBuffer) }),
    ("vkCmdCopyBuffer2", unsafe { std::mem::transmute::<PFN_vkCmdCopyBuffer2, Funzione>(crate::comandi::vkCmdCopyBuffer2) }),
    ("vkCmdCopyQueryPoolResults", unsafe { std::mem::transmute::<PFN_vkCmdCopyQueryPoolResults, Funzione>(crate::comandi::vkCmdCopyQueryPoolResults) }),
    ("vkCmdDispatch", unsafe { std::mem::transmute::<PFN_vkCmdDispatch, Funzione>(crate::comandi::vkCmdDispatch) }),
    ("vkCmdDispatchBase", unsafe { std::mem::transmute::<PFN_vkCmdDispatchBase, Funzione>(crate::comandi::vkCmdDispatchBase) }),
    ("vkCmdDispatchIndirect", unsafe { std::mem::transmute::<PFN_vkCmdDispatchIndirect, Funzione>(crate::comandi::vkCmdDispatchIndirect) }),
    ("vkCmdExecuteCommands", unsafe { std::mem::transmute::<PFN_vkCmdExecuteCommands, Funzione>(crate::comandi::vkCmdExecuteCommands) }),
    ("vkCmdFillBuffer", unsafe { std::mem::transmute::<PFN_vkCmdFillBuffer, Funzione>(crate::comandi::vkCmdFillBuffer) }),
    ("vkCmdPipelineBarrier", unsafe { std::mem::transmute::<PFN_vkCmdPipelineBarrier, Funzione>(crate::comandi::vkCmdPipelineBarrier) }),
    ("vkCmdPipelineBarrier2", unsafe { std::mem::transmute::<PFN_vkCmdPipelineBarrier2, Funzione>(crate::comandi::vkCmdPipelineBarrier2) }),
    ("vkCmdPushConstants", unsafe { std::mem::transmute::<PFN_vkCmdPushConstants, Funzione>(crate::comandi::vkCmdPushConstants) }),
    ("vkCmdResetEvent", unsafe { std::mem::transmute::<PFN_vkCmdResetEvent, Funzione>(crate::comandi::vkCmdResetEvent) }),
    ("vkCmdResetEvent2", unsafe { std::mem::transmute::<PFN_vkCmdResetEvent2, Funzione>(crate::comandi::vkCmdResetEvent2) }),
    ("vkCmdResetQueryPool", unsafe { std::mem::transmute::<PFN_vkCmdResetQueryPool, Funzione>(crate::comandi::vkCmdResetQueryPool) }),
    ("vkCmdSetEvent", unsafe { std::mem::transmute::<PFN_vkCmdSetEvent, Funzione>(crate::comandi::vkCmdSetEvent) }),
    ("vkCmdSetEvent2", unsafe { std::mem::transmute::<PFN_vkCmdSetEvent2, Funzione>(crate::comandi::vkCmdSetEvent2) }),
    ("vkCmdUpdateBuffer", unsafe { std::mem::transmute::<PFN_vkCmdUpdateBuffer, Funzione>(crate::comandi::vkCmdUpdateBuffer) }),
    ("vkCmdWaitEvents", unsafe { std::mem::transmute::<PFN_vkCmdWaitEvents, Funzione>(crate::comandi::vkCmdWaitEvents) }),
    ("vkCmdWaitEvents2", unsafe { std::mem::transmute::<PFN_vkCmdWaitEvents2, Funzione>(crate::comandi::vkCmdWaitEvents2) }),
    ("vkCmdWriteTimestamp", unsafe { std::mem::transmute::<PFN_vkCmdWriteTimestamp, Funzione>(crate::comandi::vkCmdWriteTimestamp) }),
    ("vkCmdWriteTimestamp2", unsafe { std::mem::transmute::<PFN_vkCmdWriteTimestamp2, Funzione>(crate::comandi::vkCmdWriteTimestamp2) }),
    ("vkCreateBuffer", unsafe { std::mem::transmute::<PFN_vkCreateBuffer, Funzione>(crate::memoria::vkCreateBuffer) }),
    ("vkCreateCommandPool", unsafe { std::mem::transmute::<PFN_vkCreateCommandPool, Funzione>(crate::comandi::vkCreateCommandPool) }),
    ("vkCreateComputePipelines", unsafe { std::mem::transmute::<PFN_vkCreateComputePipelines, Funzione>(crate::programmi::vkCreateComputePipelines) }),
    ("vkCreateDescriptorPool", unsafe { std::mem::transmute::<PFN_vkCreateDescriptorPool, Funzione>(crate::legami::vkCreateDescriptorPool) }),
    ("vkCreateDescriptorSetLayout", unsafe { std::mem::transmute::<PFN_vkCreateDescriptorSetLayout, Funzione>(crate::legami::vkCreateDescriptorSetLayout) }),
    ("vkCreateDescriptorUpdateTemplate", unsafe { std::mem::transmute::<PFN_vkCreateDescriptorUpdateTemplate, Funzione>(crate::legami::vkCreateDescriptorUpdateTemplate) }),
    ("vkCreateDevice", unsafe { std::mem::transmute::<PFN_vkCreateDevice, Funzione>(crate::istanza::vkCreateDevice) }),
    ("vkCreateEvent", unsafe { std::mem::transmute::<PFN_vkCreateEvent, Funzione>(crate::coda::vkCreateEvent) }),
    ("vkCreateFence", unsafe { std::mem::transmute::<PFN_vkCreateFence, Funzione>(crate::coda::vkCreateFence) }),
    ("vkCreateInstance", unsafe { std::mem::transmute::<PFN_vkCreateInstance, Funzione>(crate::istanza::vkCreateInstance) }),
    ("vkCreatePipelineCache", unsafe { std::mem::transmute::<PFN_vkCreatePipelineCache, Funzione>(crate::programmi::vkCreatePipelineCache) }),
    ("vkCreatePipelineLayout", unsafe { std::mem::transmute::<PFN_vkCreatePipelineLayout, Funzione>(crate::legami::vkCreatePipelineLayout) }),
    ("vkCreateQueryPool", unsafe { std::mem::transmute::<PFN_vkCreateQueryPool, Funzione>(crate::coda::vkCreateQueryPool) }),
    ("vkCreateSemaphore", unsafe { std::mem::transmute::<PFN_vkCreateSemaphore, Funzione>(crate::coda::vkCreateSemaphore) }),
    ("vkCreateShaderModule", unsafe { std::mem::transmute::<PFN_vkCreateShaderModule, Funzione>(crate::programmi::vkCreateShaderModule) }),
    ("vkDestroyBuffer", unsafe { std::mem::transmute::<PFN_vkDestroyBuffer, Funzione>(crate::memoria::vkDestroyBuffer) }),
    ("vkDestroyCommandPool", unsafe { std::mem::transmute::<PFN_vkDestroyCommandPool, Funzione>(crate::comandi::vkDestroyCommandPool) }),
    ("vkDestroyDescriptorPool", unsafe { std::mem::transmute::<PFN_vkDestroyDescriptorPool, Funzione>(crate::legami::vkDestroyDescriptorPool) }),
    ("vkDestroyDescriptorSetLayout", unsafe { std::mem::transmute::<PFN_vkDestroyDescriptorSetLayout, Funzione>(crate::legami::vkDestroyDescriptorSetLayout) }),
    ("vkDestroyDescriptorUpdateTemplate", unsafe { std::mem::transmute::<PFN_vkDestroyDescriptorUpdateTemplate, Funzione>(crate::legami::vkDestroyDescriptorUpdateTemplate) }),
    ("vkDestroyDevice", unsafe { std::mem::transmute::<PFN_vkDestroyDevice, Funzione>(crate::istanza::vkDestroyDevice) }),
    ("vkDestroyEvent", unsafe { std::mem::transmute::<PFN_vkDestroyEvent, Funzione>(crate::coda::vkDestroyEvent) }),
    ("vkDestroyFence", unsafe { std::mem::transmute::<PFN_vkDestroyFence, Funzione>(crate::coda::vkDestroyFence) }),
    ("vkDestroyInstance", unsafe { std::mem::transmute::<PFN_vkDestroyInstance, Funzione>(crate::istanza::vkDestroyInstance) }),
    ("vkDestroyPipeline", unsafe { std::mem::transmute::<PFN_vkDestroyPipeline, Funzione>(crate::programmi::vkDestroyPipeline) }),
    ("vkDestroyPipelineCache", unsafe { std::mem::transmute::<PFN_vkDestroyPipelineCache, Funzione>(crate::programmi::vkDestroyPipelineCache) }),
    ("vkDestroyPipelineLayout", unsafe { std::mem::transmute::<PFN_vkDestroyPipelineLayout, Funzione>(crate::legami::vkDestroyPipelineLayout) }),
    ("vkDestroyQueryPool", unsafe { std::mem::transmute::<PFN_vkDestroyQueryPool, Funzione>(crate::coda::vkDestroyQueryPool) }),
    ("vkDestroySemaphore", unsafe { std::mem::transmute::<PFN_vkDestroySemaphore, Funzione>(crate::coda::vkDestroySemaphore) }),
    ("vkDestroyShaderModule", unsafe { std::mem::transmute::<PFN_vkDestroyShaderModule, Funzione>(crate::programmi::vkDestroyShaderModule) }),
    ("vkDeviceWaitIdle", unsafe { std::mem::transmute::<PFN_vkDeviceWaitIdle, Funzione>(crate::coda::vkDeviceWaitIdle) }),
    ("vkEndCommandBuffer", unsafe { std::mem::transmute::<PFN_vkEndCommandBuffer, Funzione>(crate::comandi::vkEndCommandBuffer) }),
    ("vkEnumerateDeviceExtensionProperties", unsafe { std::mem::transmute::<PFN_vkEnumerateDeviceExtensionProperties, Funzione>(crate::istanza::vkEnumerateDeviceExtensionProperties) }),
    ("vkEnumerateDeviceLayerProperties", unsafe { std::mem::transmute::<PFN_vkEnumerateDeviceLayerProperties, Funzione>(crate::istanza::vkEnumerateDeviceLayerProperties) }),
    ("vkEnumerateInstanceExtensionProperties", unsafe { std::mem::transmute::<PFN_vkEnumerateInstanceExtensionProperties, Funzione>(crate::istanza::vkEnumerateInstanceExtensionProperties) }),
    ("vkEnumerateInstanceLayerProperties", unsafe { std::mem::transmute::<PFN_vkEnumerateInstanceLayerProperties, Funzione>(crate::istanza::vkEnumerateInstanceLayerProperties) }),
    ("vkEnumerateInstanceVersion", unsafe { std::mem::transmute::<PFN_vkEnumerateInstanceVersion, Funzione>(crate::istanza::vkEnumerateInstanceVersion) }),
    ("vkEnumeratePhysicalDeviceGroups", unsafe { std::mem::transmute::<PFN_vkEnumeratePhysicalDeviceGroups, Funzione>(crate::istanza::vkEnumeratePhysicalDeviceGroups) }),
    ("vkEnumeratePhysicalDevices", unsafe { std::mem::transmute::<PFN_vkEnumeratePhysicalDevices, Funzione>(crate::istanza::vkEnumeratePhysicalDevices) }),
    ("vkFlushMappedMemoryRanges", unsafe { std::mem::transmute::<PFN_vkFlushMappedMemoryRanges, Funzione>(crate::memoria::vkFlushMappedMemoryRanges) }),
    ("vkFreeCommandBuffers", unsafe { std::mem::transmute::<PFN_vkFreeCommandBuffers, Funzione>(crate::comandi::vkFreeCommandBuffers) }),
    ("vkFreeDescriptorSets", unsafe { std::mem::transmute::<PFN_vkFreeDescriptorSets, Funzione>(crate::legami::vkFreeDescriptorSets) }),
    ("vkFreeMemory", unsafe { std::mem::transmute::<PFN_vkFreeMemory, Funzione>(crate::memoria::vkFreeMemory) }),
    ("vkGetBufferDeviceAddress", unsafe { std::mem::transmute::<PFN_vkGetBufferDeviceAddress, Funzione>(crate::memoria::vkGetBufferDeviceAddress) }),
    ("vkGetBufferMemoryRequirements", unsafe { std::mem::transmute::<PFN_vkGetBufferMemoryRequirements, Funzione>(crate::memoria::vkGetBufferMemoryRequirements) }),
    ("vkGetBufferMemoryRequirements2", unsafe { std::mem::transmute::<PFN_vkGetBufferMemoryRequirements2, Funzione>(crate::memoria::vkGetBufferMemoryRequirements2) }),
    ("vkGetBufferOpaqueCaptureAddress", unsafe { std::mem::transmute::<PFN_vkGetBufferOpaqueCaptureAddress, Funzione>(crate::memoria::vkGetBufferOpaqueCaptureAddress) }),
    ("vkGetDescriptorSetLayoutSupport", unsafe { std::mem::transmute::<PFN_vkGetDescriptorSetLayoutSupport, Funzione>(crate::legami::vkGetDescriptorSetLayoutSupport) }),
    ("vkGetDeviceBufferMemoryRequirements", unsafe { std::mem::transmute::<PFN_vkGetDeviceBufferMemoryRequirements, Funzione>(crate::memoria::vkGetDeviceBufferMemoryRequirements) }),
    ("vkGetDeviceGroupPeerMemoryFeatures", unsafe { std::mem::transmute::<PFN_vkGetDeviceGroupPeerMemoryFeatures, Funzione>(crate::istanza::vkGetDeviceGroupPeerMemoryFeatures) }),
    ("vkGetDeviceMemoryCommitment", unsafe { std::mem::transmute::<PFN_vkGetDeviceMemoryCommitment, Funzione>(crate::memoria::vkGetDeviceMemoryCommitment) }),
    ("vkGetDeviceMemoryOpaqueCaptureAddress", unsafe { std::mem::transmute::<PFN_vkGetDeviceMemoryOpaqueCaptureAddress, Funzione>(crate::memoria::vkGetDeviceMemoryOpaqueCaptureAddress) }),
    ("vkGetDeviceProcAddr", unsafe { std::mem::transmute::<PFN_vkGetDeviceProcAddr, Funzione>(crate::vkGetDeviceProcAddr) }),
    ("vkGetDeviceQueue", unsafe { std::mem::transmute::<PFN_vkGetDeviceQueue, Funzione>(crate::istanza::vkGetDeviceQueue) }),
    ("vkGetDeviceQueue2", unsafe { std::mem::transmute::<PFN_vkGetDeviceQueue2, Funzione>(crate::istanza::vkGetDeviceQueue2) }),
    ("vkGetEventStatus", unsafe { std::mem::transmute::<PFN_vkGetEventStatus, Funzione>(crate::coda::vkGetEventStatus) }),
    ("vkGetFenceStatus", unsafe { std::mem::transmute::<PFN_vkGetFenceStatus, Funzione>(crate::coda::vkGetFenceStatus) }),
    ("vkGetInstanceProcAddr", unsafe { std::mem::transmute::<PFN_vkGetInstanceProcAddr, Funzione>(crate::vkGetInstanceProcAddr) }),
    ("vkGetPhysicalDeviceExternalBufferProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceExternalBufferProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceExternalBufferProperties) }),
    ("vkGetPhysicalDeviceExternalFenceProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceExternalFenceProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceExternalFenceProperties) }),
    ("vkGetPhysicalDeviceExternalSemaphoreProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceExternalSemaphoreProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceExternalSemaphoreProperties) }),
    ("vkGetPhysicalDeviceFeatures", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceFeatures, Funzione>(crate::istanza::vkGetPhysicalDeviceFeatures) }),
    ("vkGetPhysicalDeviceFeatures2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceFeatures2, Funzione>(crate::istanza::vkGetPhysicalDeviceFeatures2) }),
    ("vkGetPhysicalDeviceFormatProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceFormatProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceFormatProperties) }),
    ("vkGetPhysicalDeviceFormatProperties2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceFormatProperties2, Funzione>(crate::istanza::vkGetPhysicalDeviceFormatProperties2) }),
    ("vkGetPhysicalDeviceImageFormatProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceImageFormatProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceImageFormatProperties) }),
    ("vkGetPhysicalDeviceImageFormatProperties2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceImageFormatProperties2, Funzione>(crate::istanza::vkGetPhysicalDeviceImageFormatProperties2) }),
    ("vkGetPhysicalDeviceMemoryProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceMemoryProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceMemoryProperties) }),
    ("vkGetPhysicalDeviceMemoryProperties2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceMemoryProperties2, Funzione>(crate::istanza::vkGetPhysicalDeviceMemoryProperties2) }),
    ("vkGetPhysicalDeviceProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceProperties) }),
    ("vkGetPhysicalDeviceProperties2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceProperties2, Funzione>(crate::istanza::vkGetPhysicalDeviceProperties2) }),
    ("vkGetPhysicalDeviceQueueFamilyProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceQueueFamilyProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceQueueFamilyProperties) }),
    ("vkGetPhysicalDeviceQueueFamilyProperties2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceQueueFamilyProperties2, Funzione>(crate::istanza::vkGetPhysicalDeviceQueueFamilyProperties2) }),
    ("vkGetPhysicalDeviceSparseImageFormatProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceSparseImageFormatProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceSparseImageFormatProperties) }),
    ("vkGetPhysicalDeviceSparseImageFormatProperties2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceSparseImageFormatProperties2, Funzione>(crate::istanza::vkGetPhysicalDeviceSparseImageFormatProperties2) }),
    ("vkGetPipelineCacheData", unsafe { std::mem::transmute::<PFN_vkGetPipelineCacheData, Funzione>(crate::programmi::vkGetPipelineCacheData) }),
    ("vkGetQueryPoolResults", unsafe { std::mem::transmute::<PFN_vkGetQueryPoolResults, Funzione>(crate::coda::vkGetQueryPoolResults) }),
    ("vkGetSemaphoreCounterValue", unsafe { std::mem::transmute::<PFN_vkGetSemaphoreCounterValue, Funzione>(crate::coda::vkGetSemaphoreCounterValue) }),
    ("vkInvalidateMappedMemoryRanges", unsafe { std::mem::transmute::<PFN_vkInvalidateMappedMemoryRanges, Funzione>(crate::memoria::vkInvalidateMappedMemoryRanges) }),
    ("vkMapMemory", unsafe { std::mem::transmute::<PFN_vkMapMemory, Funzione>(crate::memoria::vkMapMemory) }),
    ("vkMergePipelineCaches", unsafe { std::mem::transmute::<PFN_vkMergePipelineCaches, Funzione>(crate::programmi::vkMergePipelineCaches) }),
    ("vkQueueSubmit", unsafe { std::mem::transmute::<PFN_vkQueueSubmit, Funzione>(crate::coda::vkQueueSubmit) }),
    ("vkQueueSubmit2", unsafe { std::mem::transmute::<PFN_vkQueueSubmit2, Funzione>(crate::coda::vkQueueSubmit2) }),
    ("vkQueueWaitIdle", unsafe { std::mem::transmute::<PFN_vkQueueWaitIdle, Funzione>(crate::coda::vkQueueWaitIdle) }),
    ("vkResetCommandBuffer", unsafe { std::mem::transmute::<PFN_vkResetCommandBuffer, Funzione>(crate::comandi::vkResetCommandBuffer) }),
    ("vkResetCommandPool", unsafe { std::mem::transmute::<PFN_vkResetCommandPool, Funzione>(crate::comandi::vkResetCommandPool) }),
    ("vkResetDescriptorPool", unsafe { std::mem::transmute::<PFN_vkResetDescriptorPool, Funzione>(crate::legami::vkResetDescriptorPool) }),
    ("vkResetEvent", unsafe { std::mem::transmute::<PFN_vkResetEvent, Funzione>(crate::coda::vkResetEvent) }),
    ("vkResetFences", unsafe { std::mem::transmute::<PFN_vkResetFences, Funzione>(crate::coda::vkResetFences) }),
    ("vkResetQueryPool", unsafe { std::mem::transmute::<PFN_vkResetQueryPool, Funzione>(crate::coda::vkResetQueryPool) }),
    ("vkSetEvent", unsafe { std::mem::transmute::<PFN_vkSetEvent, Funzione>(crate::coda::vkSetEvent) }),
    ("vkSignalSemaphore", unsafe { std::mem::transmute::<PFN_vkSignalSemaphore, Funzione>(crate::coda::vkSignalSemaphore) }),
    ("vkTrimCommandPool", unsafe { std::mem::transmute::<PFN_vkTrimCommandPool, Funzione>(crate::comandi::vkTrimCommandPool) }),
    ("vkUnmapMemory", unsafe { std::mem::transmute::<PFN_vkUnmapMemory, Funzione>(crate::memoria::vkUnmapMemory) }),
    ("vkUpdateDescriptorSetWithTemplate", unsafe { std::mem::transmute::<PFN_vkUpdateDescriptorSetWithTemplate, Funzione>(crate::legami::vkUpdateDescriptorSetWithTemplate) }),
    ("vkUpdateDescriptorSets", unsafe { std::mem::transmute::<PFN_vkUpdateDescriptorSets, Funzione>(crate::legami::vkUpdateDescriptorSets) }),
    ("vkWaitForFences", unsafe { std::mem::transmute::<PFN_vkWaitForFences, Funzione>(crate::coda::vkWaitForFences) }),
    ("vkWaitSemaphores", unsafe { std::mem::transmute::<PFN_vkWaitSemaphores, Funzione>(crate::coda::vkWaitSemaphores) }),
];

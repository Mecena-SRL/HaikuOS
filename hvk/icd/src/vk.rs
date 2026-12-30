//! Generato da `vk.py` dal registro pubblico di Vulkan (vk.xml, Khronos Group, Apache-2.0 OR MIT): solo ciò che questi sorgenti usano.
#![allow(non_camel_case_types, non_snake_case, non_upper_case_globals, dead_code, unused_imports)]
use std::ffi::{c_char, c_ulong, c_void};

pub const VK_ATTACHMENT_LOAD_OP_CLEAR: i32 = 1;
pub const VK_ATTACHMENT_UNUSED: u32 = !0;
pub const VK_BLEND_FACTOR_CONSTANT_ALPHA: i32 = 12;
pub const VK_BLEND_FACTOR_CONSTANT_COLOR: i32 = 10;
pub const VK_BLEND_FACTOR_DST_ALPHA: i32 = 8;
pub const VK_BLEND_FACTOR_DST_COLOR: i32 = 4;
pub const VK_BLEND_FACTOR_ONE: i32 = 1;
pub const VK_BLEND_FACTOR_ONE_MINUS_CONSTANT_ALPHA: i32 = 13;
pub const VK_BLEND_FACTOR_ONE_MINUS_CONSTANT_COLOR: i32 = 11;
pub const VK_BLEND_FACTOR_ONE_MINUS_DST_ALPHA: i32 = 9;
pub const VK_BLEND_FACTOR_ONE_MINUS_DST_COLOR: i32 = 5;
pub const VK_BLEND_FACTOR_ONE_MINUS_SRC1_ALPHA: i32 = 18;
pub const VK_BLEND_FACTOR_ONE_MINUS_SRC1_COLOR: i32 = 16;
pub const VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA: i32 = 7;
pub const VK_BLEND_FACTOR_ONE_MINUS_SRC_COLOR: i32 = 3;
pub const VK_BLEND_FACTOR_SRC1_ALPHA: i32 = 17;
pub const VK_BLEND_FACTOR_SRC1_COLOR: i32 = 15;
pub const VK_BLEND_FACTOR_SRC_ALPHA: i32 = 6;
pub const VK_BLEND_FACTOR_SRC_ALPHA_SATURATE: i32 = 14;
pub const VK_BLEND_FACTOR_SRC_COLOR: i32 = 2;
pub const VK_BLEND_FACTOR_ZERO: i32 = 0;
pub const VK_BLEND_OP_ADD: i32 = 0;
pub const VK_BLEND_OP_MAX: i32 = 4;
pub const VK_BLEND_OP_MIN: i32 = 3;
pub const VK_BLEND_OP_REVERSE_SUBTRACT: i32 = 2;
pub const VK_BLEND_OP_SUBTRACT: i32 = 1;
pub const VK_BORDER_COLOR_FLOAT_CUSTOM_EXT: i32 = 1000287003;
pub const VK_BORDER_COLOR_FLOAT_OPAQUE_BLACK: i32 = 2;
pub const VK_BORDER_COLOR_FLOAT_OPAQUE_WHITE: i32 = 4;
pub const VK_BORDER_COLOR_INT_CUSTOM_EXT: i32 = 1000287004;
pub const VK_BORDER_COLOR_INT_OPAQUE_BLACK: i32 = 3;
pub const VK_BORDER_COLOR_INT_OPAQUE_WHITE: i32 = 5;
pub const VK_COLOR_SPACE_SRGB_NONLINEAR_KHR: i32 = 0;
pub const VK_COMPONENT_SWIZZLE_A: i32 = 6;
pub const VK_COMPONENT_SWIZZLE_ONE: i32 = 2;
pub const VK_COMPONENT_SWIZZLE_R: i32 = 3;
pub const VK_COMPONENT_SWIZZLE_ZERO: i32 = 1;
pub const VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR: u32 = 1 << 3;
pub const VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR: u32 = 1 << 0;
pub const VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR: u32 = 1 << 1;
pub const VK_CONDITIONAL_RENDERING_INVERTED_BIT_EXT: u32 = 1 << 0;
pub const VK_CULL_MODE_BACK_BIT: u32 = 1 << 1;
pub const VK_CULL_MODE_FRONT_BIT: u32 = 1 << 0;
pub const VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER: i32 = 1;
pub const VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT: i32 = 10;
pub const VK_DESCRIPTOR_TYPE_SAMPLED_IMAGE: i32 = 2;
pub const VK_DESCRIPTOR_TYPE_SAMPLER: i32 = 0;
pub const VK_DESCRIPTOR_TYPE_STORAGE_BUFFER: i32 = 7;
pub const VK_DESCRIPTOR_TYPE_STORAGE_BUFFER_DYNAMIC: i32 = 9;
pub const VK_DESCRIPTOR_TYPE_STORAGE_IMAGE: i32 = 3;
pub const VK_DESCRIPTOR_TYPE_STORAGE_TEXEL_BUFFER: i32 = 5;
pub const VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER: i32 = 6;
pub const VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC: i32 = 8;
pub const VK_DESCRIPTOR_TYPE_UNIFORM_TEXEL_BUFFER: i32 = 4;
pub const VK_DEVICE_GROUP_PRESENT_MODE_LOCAL_BIT_KHR: u32 = 1 << 0;
pub const VK_DYNAMIC_STATE_ALPHA_TO_COVERAGE_ENABLE_EXT: i32 = 1000455007;
pub const VK_DYNAMIC_STATE_ALPHA_TO_ONE_ENABLE_EXT: i32 = 1000455008;
pub const VK_DYNAMIC_STATE_BLEND_CONSTANTS: i32 = 4;
pub const VK_DYNAMIC_STATE_COLOR_BLEND_ENABLE_EXT: i32 = 1000455010;
pub const VK_DYNAMIC_STATE_COLOR_BLEND_EQUATION_EXT: i32 = 1000455011;
pub const VK_DYNAMIC_STATE_COLOR_WRITE_MASK_EXT: i32 = 1000455012;
pub const VK_DYNAMIC_STATE_CULL_MODE: i32 = 1000267000;
pub const VK_DYNAMIC_STATE_DEPTH_BIAS: i32 = 3;
pub const VK_DYNAMIC_STATE_DEPTH_BIAS_ENABLE: i32 = 1000377002;
pub const VK_DYNAMIC_STATE_DEPTH_BOUNDS: i32 = 5;
pub const VK_DYNAMIC_STATE_DEPTH_BOUNDS_TEST_ENABLE: i32 = 1000267009;
pub const VK_DYNAMIC_STATE_DEPTH_CLAMP_ENABLE_EXT: i32 = 1000455003;
pub const VK_DYNAMIC_STATE_DEPTH_CLIP_ENABLE_EXT: i32 = 1000455016;
pub const VK_DYNAMIC_STATE_DEPTH_CLIP_NEGATIVE_ONE_TO_ONE_EXT: i32 = 1000455022;
pub const VK_DYNAMIC_STATE_DEPTH_COMPARE_OP: i32 = 1000267008;
pub const VK_DYNAMIC_STATE_DEPTH_TEST_ENABLE: i32 = 1000267006;
pub const VK_DYNAMIC_STATE_DEPTH_WRITE_ENABLE: i32 = 1000267007;
pub const VK_DYNAMIC_STATE_FRONT_FACE: i32 = 1000267001;
pub const VK_DYNAMIC_STATE_LINE_RASTERIZATION_MODE_EXT: i32 = 1000455020;
pub const VK_DYNAMIC_STATE_LINE_STIPPLE: i32 = 1000259000;
pub const VK_DYNAMIC_STATE_LINE_STIPPLE_ENABLE_EXT: i32 = 1000455021;
pub const VK_DYNAMIC_STATE_LINE_STIPPLE_EXT: i32 = VK_DYNAMIC_STATE_LINE_STIPPLE;
pub const VK_DYNAMIC_STATE_LINE_WIDTH: i32 = 2;
pub const VK_DYNAMIC_STATE_LOGIC_OP_ENABLE_EXT: i32 = 1000455009;
pub const VK_DYNAMIC_STATE_LOGIC_OP_EXT: i32 = 1000377003;
pub const VK_DYNAMIC_STATE_POLYGON_MODE_EXT: i32 = 1000455004;
pub const VK_DYNAMIC_STATE_PRIMITIVE_RESTART_ENABLE: i32 = 1000377004;
pub const VK_DYNAMIC_STATE_PRIMITIVE_TOPOLOGY: i32 = 1000267002;
pub const VK_DYNAMIC_STATE_PROVOKING_VERTEX_MODE_EXT: i32 = 1000455019;
pub const VK_DYNAMIC_STATE_RASTERIZATION_SAMPLES_EXT: i32 = 1000455005;
pub const VK_DYNAMIC_STATE_RASTERIZER_DISCARD_ENABLE: i32 = 1000377001;
pub const VK_DYNAMIC_STATE_SAMPLE_MASK_EXT: i32 = 1000455006;
pub const VK_DYNAMIC_STATE_SCISSOR: i32 = 1;
pub const VK_DYNAMIC_STATE_SCISSOR_WITH_COUNT: i32 = 1000267004;
pub const VK_DYNAMIC_STATE_STENCIL_COMPARE_MASK: i32 = 6;
pub const VK_DYNAMIC_STATE_STENCIL_OP: i32 = 1000267011;
pub const VK_DYNAMIC_STATE_STENCIL_REFERENCE: i32 = 8;
pub const VK_DYNAMIC_STATE_STENCIL_TEST_ENABLE: i32 = 1000267010;
pub const VK_DYNAMIC_STATE_STENCIL_WRITE_MASK: i32 = 7;
pub const VK_DYNAMIC_STATE_VERTEX_INPUT_BINDING_STRIDE: i32 = 1000267005;
pub const VK_DYNAMIC_STATE_VIEWPORT: i32 = 0;
pub const VK_DYNAMIC_STATE_VIEWPORT_WITH_COUNT: i32 = 1000267003;
pub const VK_ERROR_FEATURE_NOT_PRESENT: i32 = -8;
pub const VK_ERROR_FORMAT_NOT_SUPPORTED: i32 = -11;
pub const VK_ERROR_INITIALIZATION_FAILED: i32 = -3;
pub const VK_ERROR_OUT_OF_DEVICE_MEMORY: i32 = -2;
pub const VK_ERROR_OUT_OF_HOST_MEMORY: i32 = -1;
pub const VK_ERROR_OUT_OF_POOL_MEMORY: i32 = -1000069000;
pub const VK_ERROR_SURFACE_LOST_KHR: i32 = -1000000000;
pub const VK_ERROR_UNKNOWN: i32 = -13;
pub const VK_EVENT_RESET: i32 = 4;
pub const VK_EVENT_SET: i32 = 3;
pub const VK_FALSE: u32 = 0;
pub const VK_FENCE_CREATE_SIGNALED_BIT: u32 = 1 << 0;
pub const VK_FILTER_LINEAR: i32 = 1;
pub const VK_FORMAT_B8G8R8A8_SRGB: i32 = 50;
pub const VK_FORMAT_B8G8R8A8_UNORM: i32 = 44;
pub const VK_FORMAT_D16_UNORM: i32 = 124;
pub const VK_FORMAT_D16_UNORM_S8_UINT: i32 = 128;
pub const VK_FORMAT_D24_UNORM_S8_UINT: i32 = 129;
pub const VK_FORMAT_D32_SFLOAT: i32 = 126;
pub const VK_FORMAT_D32_SFLOAT_S8_UINT: i32 = 130;
pub const VK_FORMAT_FEATURE_2_SAMPLED_IMAGE_DEPTH_COMPARISON_BIT: u64 = 1 << 33;
pub const VK_FORMAT_FEATURE_2_STORAGE_READ_WITHOUT_FORMAT_BIT: u64 = 1 << 31;
pub const VK_FORMAT_FEATURE_2_STORAGE_WRITE_WITHOUT_FORMAT_BIT: u64 = 1 << 32;
pub const VK_FORMAT_FEATURE_BLIT_DST_BIT: u32 = 1 << 11;
pub const VK_FORMAT_FEATURE_BLIT_SRC_BIT: u32 = 1 << 10;
pub const VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BIT: u32 = 1 << 7;
pub const VK_FORMAT_FEATURE_COLOR_ATTACHMENT_BLEND_BIT: u32 = 1 << 8;
pub const VK_FORMAT_FEATURE_DEPTH_STENCIL_ATTACHMENT_BIT: u32 = 1 << 9;
pub const VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT: u32 = 1 << 0;
pub const VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT: u32 = 1 << 12;
pub const VK_FORMAT_FEATURE_STORAGE_IMAGE_ATOMIC_BIT: u32 = 1 << 2;
pub const VK_FORMAT_FEATURE_STORAGE_IMAGE_BIT: u32 = 1 << 1;
pub const VK_FORMAT_FEATURE_STORAGE_TEXEL_BUFFER_ATOMIC_BIT: u32 = 1 << 5;
pub const VK_FORMAT_FEATURE_STORAGE_TEXEL_BUFFER_BIT: u32 = 1 << 4;
pub const VK_FORMAT_FEATURE_TRANSFER_DST_BIT: u32 = 1 << 15;
pub const VK_FORMAT_FEATURE_TRANSFER_SRC_BIT: u32 = 1 << 14;
pub const VK_FORMAT_FEATURE_UNIFORM_TEXEL_BUFFER_BIT: u32 = 1 << 3;
pub const VK_FORMAT_FEATURE_VERTEX_BUFFER_BIT: u32 = 1 << 6;
pub const VK_FORMAT_R4G4_UNORM_PACK8: i32 = 1;
pub const VK_FORMAT_S8_UINT: i32 = 127;
pub const VK_FORMAT_UNDEFINED: i32 = 0;
pub const VK_FORMAT_X8_D24_UNORM_PACK32: i32 = 125;
pub const VK_FRAMEBUFFER_CREATE_IMAGELESS_BIT: u32 = 1 << 0;
pub const VK_FRONT_FACE_CLOCKWISE: i32 = 1;
pub const VK_IMAGE_ASPECT_COLOR_BIT: u32 = 1 << 0;
pub const VK_IMAGE_ASPECT_DEPTH_BIT: u32 = 1 << 1;
pub const VK_IMAGE_ASPECT_STENCIL_BIT: u32 = 1 << 2;
pub const VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT: u32 = 1 << 4;
pub const VK_IMAGE_LAYOUT_UNDEFINED: i32 = 0;
pub const VK_IMAGE_TILING_LINEAR: i32 = 1;
pub const VK_IMAGE_TILING_OPTIMAL: i32 = 0;
pub const VK_IMAGE_TYPE_1D: i32 = 0;
pub const VK_IMAGE_TYPE_2D: i32 = 1;
pub const VK_IMAGE_TYPE_3D: i32 = 2;
pub const VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT: u32 = 1 << 4;
pub const VK_IMAGE_USAGE_DEPTH_STENCIL_ATTACHMENT_BIT: u32 = 1 << 5;
pub const VK_IMAGE_USAGE_INPUT_ATTACHMENT_BIT: u32 = 1 << 7;
pub const VK_IMAGE_USAGE_SAMPLED_BIT: u32 = 1 << 2;
pub const VK_IMAGE_USAGE_STORAGE_BIT: u32 = 1 << 3;
pub const VK_IMAGE_USAGE_TRANSFER_DST_BIT: u32 = 1 << 1;
pub const VK_IMAGE_USAGE_TRANSFER_SRC_BIT: u32 = 1 << 0;
pub const VK_IMAGE_VIEW_TYPE_3D: i32 = 2;
pub const VK_INCOMPLETE: i32 = 5;
pub const VK_INDEX_TYPE_UINT16: i32 = 0;
pub const VK_INDEX_TYPE_UINT8: i32 = 1000265000;
pub const VK_INDEX_TYPE_UINT8_EXT: i32 = VK_INDEX_TYPE_UINT8;
pub const VK_LINE_RASTERIZATION_MODE_BRESENHAM: i32 = 2;
pub const VK_LINE_RASTERIZATION_MODE_BRESENHAM_EXT: i32 = VK_LINE_RASTERIZATION_MODE_BRESENHAM;
pub const VK_LINE_RASTERIZATION_MODE_RECTANGULAR_SMOOTH: i32 = 3;
pub const VK_LINE_RASTERIZATION_MODE_RECTANGULAR_SMOOTH_EXT: i32 = VK_LINE_RASTERIZATION_MODE_RECTANGULAR_SMOOTH;
pub const VK_LOGIC_OP_COPY: i32 = 3;
pub const VK_LOGIC_OP_NO_OP: i32 = 5;
pub const VK_LUID_SIZE: u32 = 8;
pub const VK_MAX_DESCRIPTION_SIZE: u32 = 256;
pub const VK_MAX_DEVICE_GROUP_SIZE: u32 = 32;
pub const VK_MAX_DRIVER_INFO_SIZE: u32 = 256;
pub const VK_MAX_DRIVER_NAME_SIZE: u32 = 256;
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
pub const VK_PIPELINE_BIND_POINT_COMPUTE: i32 = 1;
pub const VK_PIPELINE_BIND_POINT_GRAPHICS: i32 = 0;
pub const VK_PIPELINE_COMPILE_REQUIRED: i32 = 1000297000;
pub const VK_PIPELINE_CREATE_FAIL_ON_PIPELINE_COMPILE_REQUIRED_BIT: u32 = 1 << 8;
pub const VK_POINT_CLIPPING_BEHAVIOR_USER_CLIP_PLANES_ONLY: i32 = 1;
pub const VK_POLYGON_MODE_LINE: i32 = 1;
pub const VK_POLYGON_MODE_POINT: i32 = 2;
pub const VK_PRESENT_MODE_FIFO_KHR: i32 = 2;
pub const VK_PRESENT_MODE_IMMEDIATE_KHR: i32 = 0;
pub const VK_PRESENT_MODE_MAILBOX_KHR: i32 = 1;
pub const VK_PRIMITIVE_TOPOLOGY_LINE_LIST: i32 = 1;
pub const VK_PRIMITIVE_TOPOLOGY_LINE_LIST_WITH_ADJACENCY: i32 = 6;
pub const VK_PRIMITIVE_TOPOLOGY_LINE_STRIP: i32 = 2;
pub const VK_PRIMITIVE_TOPOLOGY_LINE_STRIP_WITH_ADJACENCY: i32 = 7;
pub const VK_PRIMITIVE_TOPOLOGY_POINT_LIST: i32 = 0;
pub const VK_PRIMITIVE_TOPOLOGY_TRIANGLE_FAN: i32 = 5;
pub const VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST: i32 = 3;
pub const VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST_WITH_ADJACENCY: i32 = 8;
pub const VK_PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP: i32 = 4;
pub const VK_PRIMITIVE_TOPOLOGY_TRIANGLE_STRIP_WITH_ADJACENCY: i32 = 9;
pub const VK_PROVOKING_VERTEX_MODE_LAST_VERTEX_EXT: i32 = 1;
pub const VK_QUERY_RESULT_64_BIT: u32 = 1 << 0;
pub const VK_QUERY_RESULT_PARTIAL_BIT: u32 = 1 << 3;
pub const VK_QUERY_RESULT_WAIT_BIT: u32 = 1 << 1;
pub const VK_QUERY_RESULT_WITH_AVAILABILITY_BIT: u32 = 1 << 2;
pub const VK_QUERY_TYPE_PRIMITIVES_GENERATED_EXT: i32 = 1000382000;
pub const VK_QUERY_TYPE_TRANSFORM_FEEDBACK_STREAM_EXT: i32 = 1000028004;
pub const VK_QUEUE_COMPUTE_BIT: u32 = 1 << 1;
pub const VK_QUEUE_GRAPHICS_BIT: u32 = 1 << 0;
pub const VK_QUEUE_TRANSFER_BIT: u32 = 1 << 2;
pub const VK_RENDERING_RESUMING_BIT: u32 = 1 << 2;
pub const VK_RENDERING_SUSPENDING_BIT: u32 = 1 << 1;
pub const VK_RESOLVE_MODE_NONE: u32 = 0;
pub const VK_RESOLVE_MODE_SAMPLE_ZERO_BIT: u32 = 1 << 0;
pub const VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_BORDER: i32 = 3;
pub const VK_SAMPLER_ADDRESS_MODE_MIRRORED_REPEAT: i32 = 1;
pub const VK_SAMPLER_ADDRESS_MODE_MIRROR_CLAMP_TO_EDGE: i32 = 4;
pub const VK_SAMPLER_ADDRESS_MODE_REPEAT: i32 = 0;
pub const VK_SAMPLER_MIPMAP_MODE_LINEAR: i32 = 1;
pub const VK_SAMPLE_COUNT_1_BIT: u32 = 1 << 0;
pub const VK_SAMPLE_COUNT_2_BIT: u32 = 1 << 1;
pub const VK_SAMPLE_COUNT_4_BIT: u32 = 1 << 2;
pub const VK_SAMPLE_COUNT_8_BIT: u32 = 1 << 3;
pub const VK_SEMAPHORE_TYPE_TIMELINE: i32 = 1;
pub const VK_SEMAPHORE_WAIT_ANY_BIT: u32 = 1 << 0;
pub const VK_SHADER_FLOAT_CONTROLS_INDEPENDENCE_NONE: i32 = 2;
pub const VK_SHADER_STAGE_ALL_GRAPHICS: u32 = 0x0000001F;
pub const VK_SHADER_STAGE_COMPUTE_BIT: u32 = 1 << 5;
pub const VK_SHADER_STAGE_FRAGMENT_BIT: u32 = 1 << 4;
pub const VK_SHADER_STAGE_GEOMETRY_BIT: u32 = 1 << 3;
pub const VK_SHADER_STAGE_VERTEX_BIT: u32 = 1 << 0;
pub const VK_STENCIL_FACE_BACK_BIT: u32 = 1 << 1;
pub const VK_STENCIL_FACE_FRONT_BIT: u32 = 1 << 0;
pub const VK_STRUCTURE_TYPE_BIND_IMAGE_MEMORY_SWAPCHAIN_INFO_KHR: i32 = 1000060009;
pub const VK_STRUCTURE_TYPE_FORMAT_PROPERTIES_3: i32 = 1000360000;
pub const VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO: i32 = 14;
pub const VK_STRUCTURE_TYPE_MEMORY_DEDICATED_REQUIREMENTS: i32 = 1000127000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_16BIT_STORAGE_FEATURES: i32 = 1000083000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_4444_FORMATS_FEATURES_EXT: i32 = 1000340000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_BORDER_COLOR_SWIZZLE_FEATURES_EXT: i32 = 1000411000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_CONDITIONAL_RENDERING_FEATURES_EXT: i32 = 1000081001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_CUSTOM_BORDER_COLOR_FEATURES_EXT: i32 = 1000287002;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_CUSTOM_BORDER_COLOR_PROPERTIES_EXT: i32 = 1000287001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DEPTH_CLIP_CONTROL_FEATURES_EXT: i32 = 1000355000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DEPTH_CLIP_ENABLE_FEATURES_EXT: i32 = 1000102000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DEPTH_STENCIL_RESOLVE_PROPERTIES: i32 = 1000199000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DRIVER_PROPERTIES: i32 = 1000196000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_DYNAMIC_RENDERING_FEATURES: i32 = 1000044003;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTENDED_DYNAMIC_STATE_2_FEATURES_EXT: i32 = 1000377000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTENDED_DYNAMIC_STATE_3_FEATURES_EXT: i32 = 1000455000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTENDED_DYNAMIC_STATE_3_PROPERTIES_EXT: i32 = 1000455001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_EXTENDED_DYNAMIC_STATE_FEATURES_EXT: i32 = 1000267000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2: i32 = 1000059000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FLOAT_CONTROLS_PROPERTIES: i32 = 1000197000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_HOST_QUERY_RESET_FEATURES: i32 = 1000261000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ID_PROPERTIES: i32 = 1000071004;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGELESS_FRAMEBUFFER_FEATURES: i32 = 1000108000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_IMAGE_ROBUSTNESS_FEATURES: i32 = 1000335000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_INDEX_TYPE_UINT8_FEATURES: i32 = 1000265000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_INDEX_TYPE_UINT8_FEATURES_EXT: i32 = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_INDEX_TYPE_UINT8_FEATURES;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_FEATURES: i32 = 1000259000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_FEATURES_EXT: i32 = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_FEATURES;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_PROPERTIES: i32 = 1000259002;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_PROPERTIES_EXT: i32 = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_LINE_RASTERIZATION_PROPERTIES;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_3_PROPERTIES: i32 = 1000168000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_4_FEATURES: i32 = 1000413000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_4_PROPERTIES: i32 = 1000413001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_5_FEATURES: i32 = 1000470000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_5_FEATURES_KHR: i32 = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_5_FEATURES;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_5_PROPERTIES: i32 = 1000470001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_5_PROPERTIES_KHR: i32 = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_5_PROPERTIES;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_6_FEATURES: i32 = 1000545000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_6_FEATURES_KHR: i32 = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_6_FEATURES;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_6_PROPERTIES: i32 = 1000545001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_6_PROPERTIES_KHR: i32 = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MAINTENANCE_6_PROPERTIES;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MULTIVIEW_FEATURES: i32 = 1000053001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_MULTIVIEW_PROPERTIES: i32 = 1000053002;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PIPELINE_CREATION_CACHE_CONTROL_FEATURES: i32 = 1000297000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_POINT_CLIPPING_PROPERTIES: i32 = 1000117000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PRIMITIVES_GENERATED_QUERY_FEATURES_EXT: i32 = 1000382000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PRIVATE_DATA_FEATURES: i32 = 1000295000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROTECTED_MEMORY_FEATURES: i32 = 1000145001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROTECTED_MEMORY_PROPERTIES: i32 = 1000145002;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROVOKING_VERTEX_FEATURES_EXT: i32 = 1000254000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROVOKING_VERTEX_PROPERTIES_EXT: i32 = 1000254002;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PUSH_DESCRIPTOR_PROPERTIES: i32 = 1000080000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PUSH_DESCRIPTOR_PROPERTIES_KHR: i32 = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PUSH_DESCRIPTOR_PROPERTIES;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_FEATURES_EXT: i32 = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_FEATURES_KHR;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_FEATURES_KHR: i32 = 1000286000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_PROPERTIES_EXT: i32 = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_PROPERTIES_KHR;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ROBUSTNESS_2_PROPERTIES_KHR: i32 = 1000286001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SAMPLER_YCBCR_CONVERSION_FEATURES: i32 = 1000156004;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SCALAR_BLOCK_LAYOUT_FEATURES: i32 = 1000221000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SEPARATE_DEPTH_STENCIL_LAYOUTS_FEATURES: i32 = 1000241000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_DEMOTE_TO_HELPER_INVOCATION_FEATURES: i32 = 1000276000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_DRAW_PARAMETERS_FEATURES: i32 = 1000063000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SHADER_TERMINATE_INVOCATION_FEATURES: i32 = 1000215000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_PROPERTIES: i32 = 1000094000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_SIZE_CONTROL_FEATURES: i32 = 1000225002;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SUBGROUP_SIZE_CONTROL_PROPERTIES: i32 = 1000225000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_SYNCHRONIZATION_2_FEATURES: i32 = 1000314007;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TIMELINE_SEMAPHORE_FEATURES: i32 = 1000207000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TIMELINE_SEMAPHORE_PROPERTIES: i32 = 1000207001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TRANSFORM_FEEDBACK_FEATURES_EXT: i32 = 1000028000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_TRANSFORM_FEEDBACK_PROPERTIES_EXT: i32 = 1000028001;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_UNIFIED_IMAGE_LAYOUTS_FEATURES_KHR: i32 = 1000527000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_UNIFORM_BUFFER_STANDARD_LAYOUT_FEATURES: i32 = 1000253000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VARIABLE_POINTERS_FEATURES: i32 = 1000120000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VERTEX_ATTRIBUTE_DIVISOR_FEATURES: i32 = 1000190002;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VERTEX_ATTRIBUTE_DIVISOR_FEATURES_EXT: i32 = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VERTEX_ATTRIBUTE_DIVISOR_FEATURES;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VERTEX_ATTRIBUTE_DIVISOR_PROPERTIES_EXT: i32 = 1000190000;
pub const VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_ZERO_INITIALIZE_WORKGROUP_MEMORY_FEATURES: i32 = 1000325000;
pub const VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_DEPTH_CLIP_STATE_CREATE_INFO_EXT: i32 = 1000102001;
pub const VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_LINE_STATE_CREATE_INFO: i32 = 1000259001;
pub const VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_LINE_STATE_CREATE_INFO_EXT: i32 = VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_LINE_STATE_CREATE_INFO;
pub const VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_PROVOKING_VERTEX_STATE_CREATE_INFO_EXT: i32 = 1000254001;
pub const VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_STREAM_CREATE_INFO_EXT: i32 = 1000028002;
pub const VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO: i32 = 1000044002;
pub const VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_DIVISOR_STATE_CREATE_INFO: i32 = 1000190001;
pub const VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_DIVISOR_STATE_CREATE_INFO_EXT: i32 = VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_DIVISOR_STATE_CREATE_INFO;
pub const VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_DEPTH_CLIP_CONTROL_CREATE_INFO_EXT: i32 = 1000355001;
pub const VK_STRUCTURE_TYPE_RENDER_PASS_ATTACHMENT_BEGIN_INFO: i32 = 1000108003;
pub const VK_STRUCTURE_TYPE_SAMPLER_CUSTOM_BORDER_COLOR_CREATE_INFO_EXT: i32 = 1000287000;
pub const VK_STRUCTURE_TYPE_SEMAPHORE_TYPE_CREATE_INFO: i32 = 1000207002;
pub const VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO: i32 = 16;
pub const VK_STRUCTURE_TYPE_SUBPASS_DESCRIPTION_DEPTH_STENCIL_RESOLVE: i32 = 1000199001;
pub const VK_STRUCTURE_TYPE_TIMELINE_SEMAPHORE_SUBMIT_INFO: i32 = 1000207003;
pub const VK_SUBGROUP_FEATURE_BASIC_BIT: u32 = 1 << 0;
pub const VK_SUBOPTIMAL_KHR: i32 = 1000001003;
pub const VK_SUCCESS: i32 = 0;
pub const VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR: u32 = 1 << 0;
pub const VK_TIMEOUT: i32 = 2;
pub const VK_TIME_DOMAIN_CLOCK_MONOTONIC_KHR: i32 = 1;
pub const VK_TIME_DOMAIN_DEVICE_KHR: i32 = 0;
pub const VK_TRUE: u32 = 1;
pub const VK_UUID_SIZE: u32 = 16;
pub const VK_VERTEX_INPUT_RATE_INSTANCE: i32 = 1;
pub const VK_WHOLE_SIZE: u64 = !0;
pub type PFN_vkAllocationFunction = Option<unsafe extern "system" fn()>;
pub type PFN_vkFreeFunction = Option<unsafe extern "system" fn()>;
pub type PFN_vkInternalAllocationNotification = Option<unsafe extern "system" fn()>;
pub type PFN_vkInternalFreeNotification = Option<unsafe extern "system" fn()>;
pub type PFN_vkReallocationFunction = Option<unsafe extern "system" fn()>;
pub type PFN_vkVoidFunction = Option<unsafe extern "system" fn()>;
pub type VkAccessFlags = VkFlags;
pub type VkAccessFlags2 = VkFlags64;
pub type VkAttachmentDescriptionFlags = VkFlags;
pub type VkAttachmentLoadOp = i32;
pub type VkAttachmentStoreOp = i32;
pub type VkBindDescriptorSetsInfoKHR = VkBindDescriptorSetsInfo;
pub type VkBlendFactor = i32;
pub type VkBlendOp = i32;
pub type VkBool32 = u32;
pub type VkBorderColor = i32;
pub type VkBuffer = u64;
pub type VkBufferCreateFlags = VkFlags;
pub type VkBufferUsageFlags = VkFlags;
pub type VkBufferView = u64;
pub type VkBufferViewCreateFlags = VkFlags;
pub type VkColorComponentFlags = VkFlags;
pub type VkColorSpaceKHR = i32;
pub type VkCommandBuffer = *mut c_void;
pub type VkCommandBufferLevel = i32;
pub type VkCommandBufferResetFlags = VkFlags;
pub type VkCommandBufferUsageFlags = VkFlags;
pub type VkCommandPool = u64;
pub type VkCommandPoolCreateFlags = VkFlags;
pub type VkCommandPoolResetFlags = VkFlags;
pub type VkCommandPoolTrimFlags = VkFlags;
pub type VkCompareOp = i32;
pub type VkComponentSwizzle = i32;
pub type VkCompositeAlphaFlagBitsKHR = u32;
pub type VkCompositeAlphaFlagsKHR = VkFlags;
pub type VkConditionalRenderingFlagsEXT = VkFlags;
pub type VkCullModeFlags = VkFlags;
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
pub type VkDeviceGroupPresentModeFlagsKHR = VkFlags;
pub type VkDeviceImageSubresourceInfoKHR = VkDeviceImageSubresourceInfo;
pub type VkDeviceMemory = u64;
pub type VkDeviceQueueCreateFlags = VkFlags;
pub type VkDeviceSize = u64;
pub type VkDriverId = i32;
pub type VkDynamicState = i32;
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
pub type VkFilter = i32;
pub type VkFlags = u32;
pub type VkFlags64 = u64;
pub type VkFormat = i32;
pub type VkFormatFeatureFlags = VkFlags;
pub type VkFormatFeatureFlags2 = VkFlags64;
pub type VkFramebuffer = u64;
pub type VkFramebufferCreateFlags = VkFlags;
pub type VkFrontFace = i32;
pub type VkImage = u64;
pub type VkImageAspectFlagBits = u32;
pub type VkImageAspectFlags = VkFlags;
pub type VkImageCreateFlags = VkFlags;
pub type VkImageLayout = i32;
pub type VkImageSubresource2KHR = VkImageSubresource2;
pub type VkImageTiling = i32;
pub type VkImageType = i32;
pub type VkImageUsageFlags = VkFlags;
pub type VkImageView = u64;
pub type VkImageViewCreateFlags = VkFlags;
pub type VkImageViewType = i32;
pub type VkIndexType = i32;
pub type VkInstance = *mut c_void;
pub type VkInstanceCreateFlags = VkFlags;
pub type VkLineRasterizationMode = i32;
pub type VkLineRasterizationModeEXT = VkLineRasterizationMode;
pub type VkLogicOp = i32;
pub type VkMemoryHeapFlags = VkFlags;
pub type VkMemoryMapFlags = VkFlags;
pub type VkMemoryMapInfoKHR = VkMemoryMapInfo;
pub type VkMemoryPropertyFlags = VkFlags;
pub type VkMemoryUnmapFlags = VkFlags;
pub type VkMemoryUnmapInfoKHR = VkMemoryUnmapInfo;
pub type VkObjectType = i32;
pub type VkPeerMemoryFeatureFlags = VkFlags;
pub type VkPhysicalDevice = *mut c_void;
pub type VkPhysicalDeviceIndexTypeUint8FeaturesEXT = VkPhysicalDeviceIndexTypeUint8Features;
pub type VkPhysicalDeviceLineRasterizationFeaturesEXT = VkPhysicalDeviceLineRasterizationFeatures;
pub type VkPhysicalDeviceLineRasterizationPropertiesEXT = VkPhysicalDeviceLineRasterizationProperties;
pub type VkPhysicalDeviceMaintenance5FeaturesKHR = VkPhysicalDeviceMaintenance5Features;
pub type VkPhysicalDeviceMaintenance5PropertiesKHR = VkPhysicalDeviceMaintenance5Properties;
pub type VkPhysicalDeviceMaintenance6FeaturesKHR = VkPhysicalDeviceMaintenance6Features;
pub type VkPhysicalDeviceMaintenance6PropertiesKHR = VkPhysicalDeviceMaintenance6Properties;
pub type VkPhysicalDevicePushDescriptorPropertiesKHR = VkPhysicalDevicePushDescriptorProperties;
pub type VkPhysicalDeviceRobustness2FeaturesEXT = VkPhysicalDeviceRobustness2FeaturesKHR;
pub type VkPhysicalDeviceRobustness2PropertiesEXT = VkPhysicalDeviceRobustness2PropertiesKHR;
pub type VkPhysicalDeviceType = i32;
pub type VkPhysicalDeviceVertexAttributeDivisorFeaturesEXT = VkPhysicalDeviceVertexAttributeDivisorFeatures;
pub type VkPipeline = u64;
pub type VkPipelineBindPoint = i32;
pub type VkPipelineCache = u64;
pub type VkPipelineCacheCreateFlags = VkFlags;
pub type VkPipelineColorBlendStateCreateFlags = VkFlags;
pub type VkPipelineCreateFlags = VkFlags;
pub type VkPipelineDepthStencilStateCreateFlags = VkFlags;
pub type VkPipelineDynamicStateCreateFlags = VkFlags;
pub type VkPipelineInputAssemblyStateCreateFlags = VkFlags;
pub type VkPipelineLayout = u64;
pub type VkPipelineLayoutCreateFlags = VkFlags;
pub type VkPipelineMultisampleStateCreateFlags = VkFlags;
pub type VkPipelineRasterizationDepthClipStateCreateFlagsEXT = VkFlags;
pub type VkPipelineRasterizationLineStateCreateInfoEXT = VkPipelineRasterizationLineStateCreateInfo;
pub type VkPipelineRasterizationStateCreateFlags = VkFlags;
pub type VkPipelineRasterizationStateStreamCreateFlagsEXT = VkFlags;
pub type VkPipelineShaderStageCreateFlags = VkFlags;
pub type VkPipelineStageFlagBits = u32;
pub type VkPipelineStageFlags = VkFlags;
pub type VkPipelineStageFlags2 = VkFlags64;
pub type VkPipelineTessellationStateCreateFlags = VkFlags;
pub type VkPipelineVertexInputDivisorStateCreateInfoEXT = VkPipelineVertexInputDivisorStateCreateInfo;
pub type VkPipelineVertexInputStateCreateFlags = VkFlags;
pub type VkPipelineViewportStateCreateFlags = VkFlags;
pub type VkPointClippingBehavior = i32;
pub type VkPolygonMode = i32;
pub type VkPresentModeKHR = i32;
pub type VkPrimitiveTopology = i32;
pub type VkPrivateDataSlot = u64;
pub type VkPrivateDataSlotCreateFlags = VkFlags;
pub type VkProvokingVertexModeEXT = i32;
pub type VkPushConstantsInfoKHR = VkPushConstantsInfo;
pub type VkPushDescriptorSetInfoKHR = VkPushDescriptorSetInfo;
pub type VkPushDescriptorSetWithTemplateInfoKHR = VkPushDescriptorSetWithTemplateInfo;
pub type VkQueryControlFlags = VkFlags;
pub type VkQueryPipelineStatisticFlags = VkFlags;
pub type VkQueryPool = u64;
pub type VkQueryPoolCreateFlags = VkFlags;
pub type VkQueryResultFlags = VkFlags;
pub type VkQueryType = i32;
pub type VkQueue = *mut c_void;
pub type VkQueueFlags = VkFlags;
pub type VkRenderPass = u64;
pub type VkRenderPassCreateFlags = VkFlags;
pub type VkRenderingAreaInfoKHR = VkRenderingAreaInfo;
pub type VkRenderingFlags = VkFlags;
pub type VkResolveModeFlagBits = u32;
pub type VkResolveModeFlags = VkFlags;
pub type VkResult = i32;
pub type VkSampleCountFlagBits = u32;
pub type VkSampleCountFlags = VkFlags;
pub type VkSampleMask = u32;
pub type VkSampler = u64;
pub type VkSamplerAddressMode = i32;
pub type VkSamplerCreateFlags = VkFlags;
pub type VkSamplerMipmapMode = i32;
pub type VkSemaphore = u64;
pub type VkSemaphoreCreateFlags = VkFlags;
pub type VkSemaphoreType = i32;
pub type VkSemaphoreWaitFlags = VkFlags;
pub type VkShaderFloatControlsIndependence = i32;
pub type VkShaderModule = u64;
pub type VkShaderModuleCreateFlags = VkFlags;
pub type VkShaderStageFlagBits = u32;
pub type VkShaderStageFlags = VkFlags;
pub type VkSharingMode = i32;
pub type VkSparseImageFormatFlags = VkFlags;
pub type VkSparseMemoryBindFlags = VkFlags;
pub type VkStencilFaceFlags = VkFlags;
pub type VkStencilOp = i32;
pub type VkStructureType = i32;
pub type VkSubgroupFeatureFlags = VkFlags;
pub type VkSubmitFlags = VkFlags;
pub type VkSubpassContents = i32;
pub type VkSubpassDescriptionFlags = VkFlags;
pub type VkSubresourceLayout2KHR = VkSubresourceLayout2;
pub type VkSurfaceKHR = u64;
pub type VkSurfaceTransformFlagBitsKHR = u32;
pub type VkSurfaceTransformFlagsKHR = VkFlags;
pub type VkSwapchainCreateFlagsKHR = VkFlags;
pub type VkSwapchainKHR = u64;
pub type VkTimeDomainKHR = i32;
pub type VkToolPurposeFlags = VkFlags;
pub type VkVertexInputRate = i32;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkAcquireNextImageInfoKHR { pub sType: VkStructureType, pub pNext: *const c_void, pub swapchain: VkSwapchainKHR, pub timeout: u64, pub semaphore: VkSemaphore, pub fence: VkFence, pub deviceMask: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkAllocationCallbacks { pub pUserData: *mut c_void, pub pfnAllocation: PFN_vkAllocationFunction, pub pfnReallocation: PFN_vkReallocationFunction, pub pfnFree: PFN_vkFreeFunction, pub pfnInternalAllocation: PFN_vkInternalAllocationNotification, pub pfnInternalFree: PFN_vkInternalFreeNotification }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkApplicationInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub pApplicationName: *const c_char, pub applicationVersion: u32, pub pEngineName: *const c_char, pub engineVersion: u32, pub apiVersion: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkAttachmentDescription { pub flags: VkAttachmentDescriptionFlags, pub format: VkFormat, pub samples: VkSampleCountFlagBits, pub loadOp: VkAttachmentLoadOp, pub storeOp: VkAttachmentStoreOp, pub stencilLoadOp: VkAttachmentLoadOp, pub stencilStoreOp: VkAttachmentStoreOp, pub initialLayout: VkImageLayout, pub finalLayout: VkImageLayout }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkAttachmentDescription2 { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkAttachmentDescriptionFlags, pub format: VkFormat, pub samples: VkSampleCountFlagBits, pub loadOp: VkAttachmentLoadOp, pub storeOp: VkAttachmentStoreOp, pub stencilLoadOp: VkAttachmentLoadOp, pub stencilStoreOp: VkAttachmentStoreOp, pub initialLayout: VkImageLayout, pub finalLayout: VkImageLayout }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkAttachmentReference { pub attachment: u32, pub layout: VkImageLayout }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkAttachmentReference2 { pub sType: VkStructureType, pub pNext: *const c_void, pub attachment: u32, pub layout: VkImageLayout, pub aspectMask: VkImageAspectFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBaseOutStructure { pub sType: VkStructureType, pub pNext: *mut VkBaseOutStructure }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBindBufferMemoryInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub buffer: VkBuffer, pub memory: VkDeviceMemory, pub memoryOffset: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBindDescriptorSetsInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub stageFlags: VkShaderStageFlags, pub layout: VkPipelineLayout, pub firstSet: u32, pub descriptorSetCount: u32, pub pDescriptorSets: *const VkDescriptorSet, pub dynamicOffsetCount: u32, pub pDynamicOffsets: *const u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBindImageMemoryInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub image: VkImage, pub memory: VkDeviceMemory, pub memoryOffset: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBindImageMemorySwapchainInfoKHR { pub sType: VkStructureType, pub pNext: *const c_void, pub swapchain: VkSwapchainKHR, pub imageIndex: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBindSparseInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub waitSemaphoreCount: u32, pub pWaitSemaphores: *const VkSemaphore, pub bufferBindCount: u32, pub pBufferBinds: *const VkSparseBufferMemoryBindInfo, pub imageOpaqueBindCount: u32, pub pImageOpaqueBinds: *const VkSparseImageOpaqueMemoryBindInfo, pub imageBindCount: u32, pub pImageBinds: *const VkSparseImageMemoryBindInfo, pub signalSemaphoreCount: u32, pub pSignalSemaphores: *const VkSemaphore }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBlitImageInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcImage: VkImage, pub srcImageLayout: VkImageLayout, pub dstImage: VkImage, pub dstImageLayout: VkImageLayout, pub regionCount: u32, pub pRegions: *const VkImageBlit2, pub filter: VkFilter }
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
pub struct VkBufferImageCopy { pub bufferOffset: VkDeviceSize, pub bufferRowLength: u32, pub bufferImageHeight: u32, pub imageSubresource: VkImageSubresourceLayers, pub imageOffset: VkOffset3D, pub imageExtent: VkExtent3D }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkBufferImageCopy2 { pub sType: VkStructureType, pub pNext: *const c_void, pub bufferOffset: VkDeviceSize, pub bufferRowLength: u32, pub bufferImageHeight: u32, pub imageSubresource: VkImageSubresourceLayers, pub imageOffset: VkOffset3D, pub imageExtent: VkExtent3D }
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
pub struct VkBufferViewCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkBufferViewCreateFlags, pub buffer: VkBuffer, pub format: VkFormat, pub offset: VkDeviceSize, pub range: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCalibratedTimestampInfoKHR { pub sType: VkStructureType, pub pNext: *const c_void, pub timeDomain: VkTimeDomainKHR }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkClearAttachment { pub aspectMask: VkImageAspectFlags, pub colorAttachment: u32, pub clearValue: VkClearValue }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkClearDepthStencilValue { pub depth: f32, pub stencil: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkClearRect { pub rect: VkRect2D, pub baseArrayLayer: u32, pub layerCount: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkColorBlendEquationEXT { pub srcColorBlendFactor: VkBlendFactor, pub dstColorBlendFactor: VkBlendFactor, pub colorBlendOp: VkBlendOp, pub srcAlphaBlendFactor: VkBlendFactor, pub dstAlphaBlendFactor: VkBlendFactor, pub alphaBlendOp: VkBlendOp }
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
pub struct VkComponentMapping { pub r: VkComponentSwizzle, pub g: VkComponentSwizzle, pub b: VkComponentSwizzle, pub a: VkComponentSwizzle }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkComputePipelineCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineCreateFlags, pub stage: VkPipelineShaderStageCreateInfo, pub layout: VkPipelineLayout, pub basePipelineHandle: VkPipeline, pub basePipelineIndex: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkConditionalRenderingBeginInfoEXT { pub sType: VkStructureType, pub pNext: *const c_void, pub buffer: VkBuffer, pub offset: VkDeviceSize, pub flags: VkConditionalRenderingFlagsEXT }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkConformanceVersion { pub major: u8, pub minor: u8, pub subminor: u8, pub patch: u8 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCopyBufferInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcBuffer: VkBuffer, pub dstBuffer: VkBuffer, pub regionCount: u32, pub pRegions: *const VkBufferCopy2 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCopyBufferToImageInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcBuffer: VkBuffer, pub dstImage: VkImage, pub dstImageLayout: VkImageLayout, pub regionCount: u32, pub pRegions: *const VkBufferImageCopy2 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCopyDescriptorSet { pub sType: VkStructureType, pub pNext: *const c_void, pub srcSet: VkDescriptorSet, pub srcBinding: u32, pub srcArrayElement: u32, pub dstSet: VkDescriptorSet, pub dstBinding: u32, pub dstArrayElement: u32, pub descriptorCount: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCopyImageInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcImage: VkImage, pub srcImageLayout: VkImageLayout, pub dstImage: VkImage, pub dstImageLayout: VkImageLayout, pub regionCount: u32, pub pRegions: *const VkImageCopy2 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkCopyImageToBufferInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcImage: VkImage, pub srcImageLayout: VkImageLayout, pub dstBuffer: VkBuffer, pub regionCount: u32, pub pRegions: *const VkBufferImageCopy2 }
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
pub struct VkDeviceGroupPresentCapabilitiesKHR { pub sType: VkStructureType, pub pNext: *mut c_void, pub presentMask: [u32; VK_MAX_DEVICE_GROUP_SIZE as usize], pub modes: VkDeviceGroupPresentModeFlagsKHR }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDeviceImageMemoryRequirements { pub sType: VkStructureType, pub pNext: *const c_void, pub pCreateInfo: *const VkImageCreateInfo, pub planeAspect: VkImageAspectFlagBits }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkDeviceImageSubresourceInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub pCreateInfo: *const VkImageCreateInfo, pub pSubresource: *const VkImageSubresource2 }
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
pub struct VkExtent2D { pub width: u32, pub height: u32 }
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
pub struct VkFormatProperties3 { pub sType: VkStructureType, pub pNext: *mut c_void, pub linearTilingFeatures: VkFormatFeatureFlags2, pub optimalTilingFeatures: VkFormatFeatureFlags2, pub bufferFeatures: VkFormatFeatureFlags2 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkFramebufferCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkFramebufferCreateFlags, pub renderPass: VkRenderPass, pub attachmentCount: u32, pub pAttachments: *const VkImageView, pub width: u32, pub height: u32, pub layers: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkGraphicsPipelineCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineCreateFlags, pub stageCount: u32, pub pStages: *const VkPipelineShaderStageCreateInfo, pub pVertexInputState: *const VkPipelineVertexInputStateCreateInfo, pub pInputAssemblyState: *const VkPipelineInputAssemblyStateCreateInfo, pub pTessellationState: *const VkPipelineTessellationStateCreateInfo, pub pViewportState: *const VkPipelineViewportStateCreateInfo, pub pRasterizationState: *const VkPipelineRasterizationStateCreateInfo, pub pMultisampleState: *const VkPipelineMultisampleStateCreateInfo, pub pDepthStencilState: *const VkPipelineDepthStencilStateCreateInfo, pub pColorBlendState: *const VkPipelineColorBlendStateCreateInfo, pub pDynamicState: *const VkPipelineDynamicStateCreateInfo, pub layout: VkPipelineLayout, pub renderPass: VkRenderPass, pub subpass: u32, pub basePipelineHandle: VkPipeline, pub basePipelineIndex: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageBlit { pub srcSubresource: VkImageSubresourceLayers, pub srcOffsets: [VkOffset3D; 2], pub dstSubresource: VkImageSubresourceLayers, pub dstOffsets: [VkOffset3D; 2] }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageBlit2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcSubresource: VkImageSubresourceLayers, pub srcOffsets: [VkOffset3D; 2], pub dstSubresource: VkImageSubresourceLayers, pub dstOffsets: [VkOffset3D; 2] }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageCopy { pub srcSubresource: VkImageSubresourceLayers, pub srcOffset: VkOffset3D, pub dstSubresource: VkImageSubresourceLayers, pub dstOffset: VkOffset3D, pub extent: VkExtent3D }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageCopy2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcSubresource: VkImageSubresourceLayers, pub srcOffset: VkOffset3D, pub dstSubresource: VkImageSubresourceLayers, pub dstOffset: VkOffset3D, pub extent: VkExtent3D }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkImageCreateFlags, pub imageType: VkImageType, pub format: VkFormat, pub extent: VkExtent3D, pub mipLevels: u32, pub arrayLayers: u32, pub samples: VkSampleCountFlagBits, pub tiling: VkImageTiling, pub usage: VkImageUsageFlags, pub sharingMode: VkSharingMode, pub queueFamilyIndexCount: u32, pub pQueueFamilyIndices: *const u32, pub initialLayout: VkImageLayout }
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
pub struct VkImageMemoryRequirementsInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub image: VkImage }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageResolve { pub srcSubresource: VkImageSubresourceLayers, pub srcOffset: VkOffset3D, pub dstSubresource: VkImageSubresourceLayers, pub dstOffset: VkOffset3D, pub extent: VkExtent3D }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageResolve2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcSubresource: VkImageSubresourceLayers, pub srcOffset: VkOffset3D, pub dstSubresource: VkImageSubresourceLayers, pub dstOffset: VkOffset3D, pub extent: VkExtent3D }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageSparseMemoryRequirementsInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub image: VkImage }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageSubresource { pub aspectMask: VkImageAspectFlags, pub mipLevel: u32, pub arrayLayer: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageSubresource2 { pub sType: VkStructureType, pub pNext: *mut c_void, pub imageSubresource: VkImageSubresource }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageSubresourceLayers { pub aspectMask: VkImageAspectFlags, pub mipLevel: u32, pub baseArrayLayer: u32, pub layerCount: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageSubresourceRange { pub aspectMask: VkImageAspectFlags, pub baseMipLevel: u32, pub levelCount: u32, pub baseArrayLayer: u32, pub layerCount: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkImageViewCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkImageViewCreateFlags, pub image: VkImage, pub viewType: VkImageViewType, pub format: VkFormat, pub components: VkComponentMapping, pub subresourceRange: VkImageSubresourceRange }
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
pub struct VkMemoryMapInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkMemoryMapFlags, pub memory: VkDeviceMemory, pub offset: VkDeviceSize, pub size: VkDeviceSize }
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
pub struct VkMemoryUnmapInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkMemoryUnmapFlags, pub memory: VkDeviceMemory }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkOffset2D { pub x: i32, pub y: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkOffset3D { pub x: i32, pub y: i32, pub z: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDevice16BitStorageFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub storageBuffer16BitAccess: VkBool32, pub uniformAndStorageBuffer16BitAccess: VkBool32, pub storagePushConstant16: VkBool32, pub storageInputOutput16: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDevice4444FormatsFeaturesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub formatA4R4G4B4: VkBool32, pub formatA4B4G4R4: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceBorderColorSwizzleFeaturesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub borderColorSwizzle: VkBool32, pub borderColorSwizzleFromImage: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceConditionalRenderingFeaturesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub conditionalRendering: VkBool32, pub inheritedConditionalRendering: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceCustomBorderColorFeaturesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub customBorderColors: VkBool32, pub customBorderColorWithoutFormat: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceCustomBorderColorPropertiesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub maxCustomBorderColorSamplers: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceDepthClipControlFeaturesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub depthClipControl: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceDepthClipEnableFeaturesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub depthClipEnable: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceDepthStencilResolveProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub supportedDepthResolveModes: VkResolveModeFlags, pub supportedStencilResolveModes: VkResolveModeFlags, pub independentResolveNone: VkBool32, pub independentResolve: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceDriverProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub driverID: VkDriverId, pub driverName: [c_char; VK_MAX_DRIVER_NAME_SIZE as usize], pub driverInfo: [c_char; VK_MAX_DRIVER_INFO_SIZE as usize], pub conformanceVersion: VkConformanceVersion }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceDynamicRenderingFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub dynamicRendering: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceExtendedDynamicState2FeaturesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub extendedDynamicState2: VkBool32, pub extendedDynamicState2LogicOp: VkBool32, pub extendedDynamicState2PatchControlPoints: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceExtendedDynamicState3FeaturesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub extendedDynamicState3TessellationDomainOrigin: VkBool32, pub extendedDynamicState3DepthClampEnable: VkBool32, pub extendedDynamicState3PolygonMode: VkBool32, pub extendedDynamicState3RasterizationSamples: VkBool32, pub extendedDynamicState3SampleMask: VkBool32, pub extendedDynamicState3AlphaToCoverageEnable: VkBool32, pub extendedDynamicState3AlphaToOneEnable: VkBool32, pub extendedDynamicState3LogicOpEnable: VkBool32, pub extendedDynamicState3ColorBlendEnable: VkBool32, pub extendedDynamicState3ColorBlendEquation: VkBool32, pub extendedDynamicState3ColorWriteMask: VkBool32, pub extendedDynamicState3RasterizationStream: VkBool32, pub extendedDynamicState3ConservativeRasterizationMode: VkBool32, pub extendedDynamicState3ExtraPrimitiveOverestimationSize: VkBool32, pub extendedDynamicState3DepthClipEnable: VkBool32, pub extendedDynamicState3SampleLocationsEnable: VkBool32, pub extendedDynamicState3ColorBlendAdvanced: VkBool32, pub extendedDynamicState3ProvokingVertexMode: VkBool32, pub extendedDynamicState3LineRasterizationMode: VkBool32, pub extendedDynamicState3LineStippleEnable: VkBool32, pub extendedDynamicState3DepthClipNegativeOneToOne: VkBool32, pub extendedDynamicState3ViewportWScalingEnable: VkBool32, pub extendedDynamicState3ViewportSwizzle: VkBool32, pub extendedDynamicState3CoverageToColorEnable: VkBool32, pub extendedDynamicState3CoverageToColorLocation: VkBool32, pub extendedDynamicState3CoverageModulationMode: VkBool32, pub extendedDynamicState3CoverageModulationTableEnable: VkBool32, pub extendedDynamicState3CoverageModulationTable: VkBool32, pub extendedDynamicState3CoverageReductionMode: VkBool32, pub extendedDynamicState3RepresentativeFragmentTestEnable: VkBool32, pub extendedDynamicState3ShadingRateImageEnable: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceExtendedDynamicState3PropertiesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub dynamicPrimitiveTopologyUnrestricted: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceExtendedDynamicStateFeaturesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub extendedDynamicState: VkBool32 }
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
pub struct VkPhysicalDeviceFloatControlsProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub denormBehaviorIndependence: VkShaderFloatControlsIndependence, pub roundingModeIndependence: VkShaderFloatControlsIndependence, pub shaderSignedZeroInfNanPreserveFloat16: VkBool32, pub shaderSignedZeroInfNanPreserveFloat32: VkBool32, pub shaderSignedZeroInfNanPreserveFloat64: VkBool32, pub shaderDenormPreserveFloat16: VkBool32, pub shaderDenormPreserveFloat32: VkBool32, pub shaderDenormPreserveFloat64: VkBool32, pub shaderDenormFlushToZeroFloat16: VkBool32, pub shaderDenormFlushToZeroFloat32: VkBool32, pub shaderDenormFlushToZeroFloat64: VkBool32, pub shaderRoundingModeRTEFloat16: VkBool32, pub shaderRoundingModeRTEFloat32: VkBool32, pub shaderRoundingModeRTEFloat64: VkBool32, pub shaderRoundingModeRTZFloat16: VkBool32, pub shaderRoundingModeRTZFloat32: VkBool32, pub shaderRoundingModeRTZFloat64: VkBool32 }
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
pub struct VkPhysicalDeviceImageRobustnessFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub robustImageAccess: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceImagelessFramebufferFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub imagelessFramebuffer: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceIndexTypeUint8Features { pub sType: VkStructureType, pub pNext: *mut c_void, pub indexTypeUint8: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceLimits { pub maxImageDimension1D: u32, pub maxImageDimension2D: u32, pub maxImageDimension3D: u32, pub maxImageDimensionCube: u32, pub maxImageArrayLayers: u32, pub maxTexelBufferElements: u32, pub maxUniformBufferRange: u32, pub maxStorageBufferRange: u32, pub maxPushConstantsSize: u32, pub maxMemoryAllocationCount: u32, pub maxSamplerAllocationCount: u32, pub bufferImageGranularity: VkDeviceSize, pub sparseAddressSpaceSize: VkDeviceSize, pub maxBoundDescriptorSets: u32, pub maxPerStageDescriptorSamplers: u32, pub maxPerStageDescriptorUniformBuffers: u32, pub maxPerStageDescriptorStorageBuffers: u32, pub maxPerStageDescriptorSampledImages: u32, pub maxPerStageDescriptorStorageImages: u32, pub maxPerStageDescriptorInputAttachments: u32, pub maxPerStageResources: u32, pub maxDescriptorSetSamplers: u32, pub maxDescriptorSetUniformBuffers: u32, pub maxDescriptorSetUniformBuffersDynamic: u32, pub maxDescriptorSetStorageBuffers: u32, pub maxDescriptorSetStorageBuffersDynamic: u32, pub maxDescriptorSetSampledImages: u32, pub maxDescriptorSetStorageImages: u32, pub maxDescriptorSetInputAttachments: u32, pub maxVertexInputAttributes: u32, pub maxVertexInputBindings: u32, pub maxVertexInputAttributeOffset: u32, pub maxVertexInputBindingStride: u32, pub maxVertexOutputComponents: u32, pub maxTessellationGenerationLevel: u32, pub maxTessellationPatchSize: u32, pub maxTessellationControlPerVertexInputComponents: u32, pub maxTessellationControlPerVertexOutputComponents: u32, pub maxTessellationControlPerPatchOutputComponents: u32, pub maxTessellationControlTotalOutputComponents: u32, pub maxTessellationEvaluationInputComponents: u32, pub maxTessellationEvaluationOutputComponents: u32, pub maxGeometryShaderInvocations: u32, pub maxGeometryInputComponents: u32, pub maxGeometryOutputComponents: u32, pub maxGeometryOutputVertices: u32, pub maxGeometryTotalOutputComponents: u32, pub maxFragmentInputComponents: u32, pub maxFragmentOutputAttachments: u32, pub maxFragmentDualSrcAttachments: u32, pub maxFragmentCombinedOutputResources: u32, pub maxComputeSharedMemorySize: u32, pub maxComputeWorkGroupCount: [u32; 3], pub maxComputeWorkGroupInvocations: u32, pub maxComputeWorkGroupSize: [u32; 3], pub subPixelPrecisionBits: u32, pub subTexelPrecisionBits: u32, pub mipmapPrecisionBits: u32, pub maxDrawIndexedIndexValue: u32, pub maxDrawIndirectCount: u32, pub maxSamplerLodBias: f32, pub maxSamplerAnisotropy: f32, pub maxViewports: u32, pub maxViewportDimensions: [u32; 2], pub viewportBoundsRange: [f32; 2], pub viewportSubPixelBits: u32, pub minMemoryMapAlignment: usize, pub minTexelBufferOffsetAlignment: VkDeviceSize, pub minUniformBufferOffsetAlignment: VkDeviceSize, pub minStorageBufferOffsetAlignment: VkDeviceSize, pub minTexelOffset: i32, pub maxTexelOffset: u32, pub minTexelGatherOffset: i32, pub maxTexelGatherOffset: u32, pub minInterpolationOffset: f32, pub maxInterpolationOffset: f32, pub subPixelInterpolationOffsetBits: u32, pub maxFramebufferWidth: u32, pub maxFramebufferHeight: u32, pub maxFramebufferLayers: u32, pub framebufferColorSampleCounts: VkSampleCountFlags, pub framebufferDepthSampleCounts: VkSampleCountFlags, pub framebufferStencilSampleCounts: VkSampleCountFlags, pub framebufferNoAttachmentsSampleCounts: VkSampleCountFlags, pub maxColorAttachments: u32, pub sampledImageColorSampleCounts: VkSampleCountFlags, pub sampledImageIntegerSampleCounts: VkSampleCountFlags, pub sampledImageDepthSampleCounts: VkSampleCountFlags, pub sampledImageStencilSampleCounts: VkSampleCountFlags, pub storageImageSampleCounts: VkSampleCountFlags, pub maxSampleMaskWords: u32, pub timestampComputeAndGraphics: VkBool32, pub timestampPeriod: f32, pub maxClipDistances: u32, pub maxCullDistances: u32, pub maxCombinedClipAndCullDistances: u32, pub discreteQueuePriorities: u32, pub pointSizeRange: [f32; 2], pub lineWidthRange: [f32; 2], pub pointSizeGranularity: f32, pub lineWidthGranularity: f32, pub strictLines: VkBool32, pub standardSampleLocations: VkBool32, pub optimalBufferCopyOffsetAlignment: VkDeviceSize, pub optimalBufferCopyRowPitchAlignment: VkDeviceSize, pub nonCoherentAtomSize: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceLineRasterizationFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub rectangularLines: VkBool32, pub bresenhamLines: VkBool32, pub smoothLines: VkBool32, pub stippledRectangularLines: VkBool32, pub stippledBresenhamLines: VkBool32, pub stippledSmoothLines: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceLineRasterizationProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub lineSubPixelPrecisionBits: u32 }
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
pub struct VkPhysicalDeviceMaintenance5Features { pub sType: VkStructureType, pub pNext: *mut c_void, pub maintenance5: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceMaintenance5Properties { pub sType: VkStructureType, pub pNext: *mut c_void, pub earlyFragmentMultisampleCoverageAfterSampleCounting: VkBool32, pub earlyFragmentSampleMaskTestBeforeSampleCounting: VkBool32, pub depthStencilSwizzleOneSupport: VkBool32, pub polygonModePointSize: VkBool32, pub nonStrictSinglePixelWideLinesUseParallelogram: VkBool32, pub nonStrictWideLinesUseParallelogram: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceMaintenance6Features { pub sType: VkStructureType, pub pNext: *mut c_void, pub maintenance6: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceMaintenance6Properties { pub sType: VkStructureType, pub pNext: *mut c_void, pub blockTexelViewCompatibleMultipleLayers: VkBool32, pub maxCombinedImageSamplerDescriptorCount: u32, pub fragmentShadingRateClampCombinerInputs: VkBool32 }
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
pub struct VkPhysicalDevicePipelineCreationCacheControlFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub pipelineCreationCacheControl: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDevicePointClippingProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub pointClippingBehavior: VkPointClippingBehavior }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDevicePrimitivesGeneratedQueryFeaturesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub primitivesGeneratedQuery: VkBool32, pub primitivesGeneratedQueryWithRasterizerDiscard: VkBool32, pub primitivesGeneratedQueryWithNonZeroStreams: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDevicePrivateDataFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub privateData: VkBool32 }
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
pub struct VkPhysicalDeviceProvokingVertexFeaturesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub provokingVertexLast: VkBool32, pub transformFeedbackPreservesProvokingVertex: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceProvokingVertexPropertiesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub provokingVertexModePerPipeline: VkBool32, pub transformFeedbackPreservesTriangleFanProvokingVertex: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDevicePushDescriptorProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub maxPushDescriptors: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceRobustness2FeaturesKHR { pub sType: VkStructureType, pub pNext: *mut c_void, pub robustBufferAccess2: VkBool32, pub robustImageAccess2: VkBool32, pub nullDescriptor: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceRobustness2PropertiesKHR { pub sType: VkStructureType, pub pNext: *mut c_void, pub robustStorageBufferAccessSizeAlignment: VkDeviceSize, pub robustUniformBufferAccessSizeAlignment: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceSamplerYcbcrConversionFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub samplerYcbcrConversion: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceScalarBlockLayoutFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub scalarBlockLayout: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceSeparateDepthStencilLayoutsFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub separateDepthStencilLayouts: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceShaderDemoteToHelperInvocationFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub shaderDemoteToHelperInvocation: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceShaderDrawParametersFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub shaderDrawParameters: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceShaderTerminateInvocationFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub shaderTerminateInvocation: VkBool32 }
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
pub struct VkPhysicalDeviceSubgroupSizeControlFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub subgroupSizeControl: VkBool32, pub computeFullSubgroups: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceSubgroupSizeControlProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub minSubgroupSize: u32, pub maxSubgroupSize: u32, pub maxComputeWorkgroupSubgroups: u32, pub requiredSubgroupSizeStages: VkShaderStageFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceSurfaceInfo2KHR { pub sType: VkStructureType, pub pNext: *const c_void, pub surface: VkSurfaceKHR }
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
pub struct VkPhysicalDeviceToolProperties { pub sType: VkStructureType, pub pNext: *mut c_void, pub name: [c_char; VK_MAX_EXTENSION_NAME_SIZE as usize], pub version: [c_char; VK_MAX_EXTENSION_NAME_SIZE as usize], pub purposes: VkToolPurposeFlags, pub description: [c_char; VK_MAX_DESCRIPTION_SIZE as usize], pub layer: [c_char; VK_MAX_EXTENSION_NAME_SIZE as usize] }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceTransformFeedbackFeaturesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub transformFeedback: VkBool32, pub geometryStreams: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceTransformFeedbackPropertiesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub maxTransformFeedbackStreams: u32, pub maxTransformFeedbackBuffers: u32, pub maxTransformFeedbackBufferSize: VkDeviceSize, pub maxTransformFeedbackStreamDataSize: u32, pub maxTransformFeedbackBufferDataSize: u32, pub maxTransformFeedbackBufferDataStride: u32, pub transformFeedbackQueries: VkBool32, pub transformFeedbackStreamsLinesTriangles: VkBool32, pub transformFeedbackRasterizationStreamSelect: VkBool32, pub transformFeedbackDraw: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceUnifiedImageLayoutsFeaturesKHR { pub sType: VkStructureType, pub pNext: *mut c_void, pub unifiedImageLayouts: VkBool32, pub unifiedImageLayoutsVideo: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceUniformBufferStandardLayoutFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub uniformBufferStandardLayout: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceVariablePointersFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub variablePointersStorageBuffer: VkBool32, pub variablePointers: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceVertexAttributeDivisorFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub vertexAttributeInstanceRateDivisor: VkBool32, pub vertexAttributeInstanceRateZeroDivisor: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceVertexAttributeDivisorPropertiesEXT { pub sType: VkStructureType, pub pNext: *mut c_void, pub maxVertexAttribDivisor: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPhysicalDeviceZeroInitializeWorkgroupMemoryFeatures { pub sType: VkStructureType, pub pNext: *mut c_void, pub shaderZeroInitializeWorkgroupMemory: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineCacheCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineCacheCreateFlags, pub initialDataSize: usize, pub pInitialData: *const c_void }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineColorBlendAttachmentState { pub blendEnable: VkBool32, pub srcColorBlendFactor: VkBlendFactor, pub dstColorBlendFactor: VkBlendFactor, pub colorBlendOp: VkBlendOp, pub srcAlphaBlendFactor: VkBlendFactor, pub dstAlphaBlendFactor: VkBlendFactor, pub alphaBlendOp: VkBlendOp, pub colorWriteMask: VkColorComponentFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineColorBlendStateCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineColorBlendStateCreateFlags, pub logicOpEnable: VkBool32, pub logicOp: VkLogicOp, pub attachmentCount: u32, pub pAttachments: *const VkPipelineColorBlendAttachmentState, pub blendConstants: [f32; 4] }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineDepthStencilStateCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineDepthStencilStateCreateFlags, pub depthTestEnable: VkBool32, pub depthWriteEnable: VkBool32, pub depthCompareOp: VkCompareOp, pub depthBoundsTestEnable: VkBool32, pub stencilTestEnable: VkBool32, pub front: VkStencilOpState, pub back: VkStencilOpState, pub minDepthBounds: f32, pub maxDepthBounds: f32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineDynamicStateCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineDynamicStateCreateFlags, pub dynamicStateCount: u32, pub pDynamicStates: *const VkDynamicState }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineInputAssemblyStateCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineInputAssemblyStateCreateFlags, pub topology: VkPrimitiveTopology, pub primitiveRestartEnable: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineLayoutCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineLayoutCreateFlags, pub setLayoutCount: u32, pub pSetLayouts: *const VkDescriptorSetLayout, pub pushConstantRangeCount: u32, pub pPushConstantRanges: *const VkPushConstantRange }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineMultisampleStateCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineMultisampleStateCreateFlags, pub rasterizationSamples: VkSampleCountFlagBits, pub sampleShadingEnable: VkBool32, pub minSampleShading: f32, pub pSampleMask: *const VkSampleMask, pub alphaToCoverageEnable: VkBool32, pub alphaToOneEnable: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineRasterizationDepthClipStateCreateInfoEXT { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineRasterizationDepthClipStateCreateFlagsEXT, pub depthClipEnable: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineRasterizationLineStateCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub lineRasterizationMode: VkLineRasterizationMode, pub stippledLineEnable: VkBool32, pub lineStippleFactor: u32, pub lineStipplePattern: u16 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineRasterizationProvokingVertexStateCreateInfoEXT { pub sType: VkStructureType, pub pNext: *const c_void, pub provokingVertexMode: VkProvokingVertexModeEXT }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineRasterizationStateCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineRasterizationStateCreateFlags, pub depthClampEnable: VkBool32, pub rasterizerDiscardEnable: VkBool32, pub polygonMode: VkPolygonMode, pub cullMode: VkCullModeFlags, pub frontFace: VkFrontFace, pub depthBiasEnable: VkBool32, pub depthBiasConstantFactor: f32, pub depthBiasClamp: f32, pub depthBiasSlopeFactor: f32, pub lineWidth: f32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineRasterizationStateStreamCreateInfoEXT { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineRasterizationStateStreamCreateFlagsEXT, pub rasterizationStream: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineRenderingCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub viewMask: u32, pub colorAttachmentCount: u32, pub pColorAttachmentFormats: *const VkFormat, pub depthAttachmentFormat: VkFormat, pub stencilAttachmentFormat: VkFormat }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineShaderStageCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineShaderStageCreateFlags, pub stage: VkShaderStageFlagBits, pub module: VkShaderModule, pub pName: *const c_char, pub pSpecializationInfo: *const VkSpecializationInfo }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineTessellationStateCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineTessellationStateCreateFlags, pub patchControlPoints: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineVertexInputDivisorStateCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub vertexBindingDivisorCount: u32, pub pVertexBindingDivisors: *const VkVertexInputBindingDivisorDescription }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineVertexInputStateCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineVertexInputStateCreateFlags, pub vertexBindingDescriptionCount: u32, pub pVertexBindingDescriptions: *const VkVertexInputBindingDescription, pub vertexAttributeDescriptionCount: u32, pub pVertexAttributeDescriptions: *const VkVertexInputAttributeDescription }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineViewportDepthClipControlCreateInfoEXT { pub sType: VkStructureType, pub pNext: *const c_void, pub negativeOneToOne: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPipelineViewportStateCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPipelineViewportStateCreateFlags, pub viewportCount: u32, pub pViewports: *const VkViewport, pub scissorCount: u32, pub pScissors: *const VkRect2D }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPresentInfoKHR { pub sType: VkStructureType, pub pNext: *const c_void, pub waitSemaphoreCount: u32, pub pWaitSemaphores: *const VkSemaphore, pub swapchainCount: u32, pub pSwapchains: *const VkSwapchainKHR, pub pImageIndices: *const u32, pub pResults: *mut VkResult }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPrivateDataSlotCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkPrivateDataSlotCreateFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPushConstantRange { pub stageFlags: VkShaderStageFlags, pub offset: u32, pub size: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPushConstantsInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub layout: VkPipelineLayout, pub stageFlags: VkShaderStageFlags, pub offset: u32, pub size: u32, pub pValues: *const c_void }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPushDescriptorSetInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub stageFlags: VkShaderStageFlags, pub layout: VkPipelineLayout, pub set: u32, pub descriptorWriteCount: u32, pub pDescriptorWrites: *const VkWriteDescriptorSet }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkPushDescriptorSetWithTemplateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub descriptorUpdateTemplate: VkDescriptorUpdateTemplate, pub layout: VkPipelineLayout, pub set: u32, pub pData: *const c_void }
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
pub struct VkRect2D { pub offset: VkOffset2D, pub extent: VkExtent2D }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkRenderPassAttachmentBeginInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub attachmentCount: u32, pub pAttachments: *const VkImageView }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkRenderPassBeginInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub renderPass: VkRenderPass, pub framebuffer: VkFramebuffer, pub renderArea: VkRect2D, pub clearValueCount: u32, pub pClearValues: *const VkClearValue }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkRenderPassCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkRenderPassCreateFlags, pub attachmentCount: u32, pub pAttachments: *const VkAttachmentDescription, pub subpassCount: u32, pub pSubpasses: *const VkSubpassDescription, pub dependencyCount: u32, pub pDependencies: *const VkSubpassDependency }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkRenderPassCreateInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkRenderPassCreateFlags, pub attachmentCount: u32, pub pAttachments: *const VkAttachmentDescription2, pub subpassCount: u32, pub pSubpasses: *const VkSubpassDescription2, pub dependencyCount: u32, pub pDependencies: *const VkSubpassDependency2, pub correlatedViewMaskCount: u32, pub pCorrelatedViewMasks: *const u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkRenderingAreaInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub viewMask: u32, pub colorAttachmentCount: u32, pub pColorAttachmentFormats: *const VkFormat, pub depthAttachmentFormat: VkFormat, pub stencilAttachmentFormat: VkFormat }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkRenderingAttachmentInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub imageView: VkImageView, pub imageLayout: VkImageLayout, pub resolveMode: VkResolveModeFlagBits, pub resolveImageView: VkImageView, pub resolveImageLayout: VkImageLayout, pub loadOp: VkAttachmentLoadOp, pub storeOp: VkAttachmentStoreOp, pub clearValue: VkClearValue }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkRenderingInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkRenderingFlags, pub renderArea: VkRect2D, pub layerCount: u32, pub viewMask: u32, pub colorAttachmentCount: u32, pub pColorAttachments: *const VkRenderingAttachmentInfo, pub pDepthAttachment: *const VkRenderingAttachmentInfo, pub pStencilAttachment: *const VkRenderingAttachmentInfo }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkResolveImageInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcImage: VkImage, pub srcImageLayout: VkImageLayout, pub dstImage: VkImage, pub dstImageLayout: VkImageLayout, pub regionCount: u32, pub pRegions: *const VkImageResolve2 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSamplerCreateInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkSamplerCreateFlags, pub magFilter: VkFilter, pub minFilter: VkFilter, pub mipmapMode: VkSamplerMipmapMode, pub addressModeU: VkSamplerAddressMode, pub addressModeV: VkSamplerAddressMode, pub addressModeW: VkSamplerAddressMode, pub mipLodBias: f32, pub anisotropyEnable: VkBool32, pub maxAnisotropy: f32, pub compareEnable: VkBool32, pub compareOp: VkCompareOp, pub minLod: f32, pub maxLod: f32, pub borderColor: VkBorderColor, pub unnormalizedCoordinates: VkBool32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSamplerCustomBorderColorCreateInfoEXT { pub sType: VkStructureType, pub pNext: *const c_void, pub customBorderColor: VkClearColorValue, pub format: VkFormat }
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
pub struct VkSparseBufferMemoryBindInfo { pub buffer: VkBuffer, pub bindCount: u32, pub pBinds: *const VkSparseMemoryBind }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSparseImageFormatProperties { pub aspectMask: VkImageAspectFlags, pub imageGranularity: VkExtent3D, pub flags: VkSparseImageFormatFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSparseImageFormatProperties2 { pub sType: VkStructureType, pub pNext: *mut c_void, pub properties: VkSparseImageFormatProperties }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSparseImageMemoryBind { pub subresource: VkImageSubresource, pub offset: VkOffset3D, pub extent: VkExtent3D, pub memory: VkDeviceMemory, pub memoryOffset: VkDeviceSize, pub flags: VkSparseMemoryBindFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSparseImageMemoryBindInfo { pub image: VkImage, pub bindCount: u32, pub pBinds: *const VkSparseImageMemoryBind }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSparseImageMemoryRequirements { pub formatProperties: VkSparseImageFormatProperties, pub imageMipTailFirstLod: u32, pub imageMipTailSize: VkDeviceSize, pub imageMipTailOffset: VkDeviceSize, pub imageMipTailStride: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSparseImageMemoryRequirements2 { pub sType: VkStructureType, pub pNext: *mut c_void, pub memoryRequirements: VkSparseImageMemoryRequirements }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSparseImageOpaqueMemoryBindInfo { pub image: VkImage, pub bindCount: u32, pub pBinds: *const VkSparseMemoryBind }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSparseMemoryBind { pub resourceOffset: VkDeviceSize, pub size: VkDeviceSize, pub memory: VkDeviceMemory, pub memoryOffset: VkDeviceSize, pub flags: VkSparseMemoryBindFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSpecializationInfo { pub mapEntryCount: u32, pub pMapEntries: *const VkSpecializationMapEntry, pub dataSize: usize, pub pData: *const c_void }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSpecializationMapEntry { pub constantID: u32, pub offset: u32, pub size: usize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkStencilOpState { pub failOp: VkStencilOp, pub passOp: VkStencilOp, pub depthFailOp: VkStencilOp, pub compareOp: VkCompareOp, pub compareMask: u32, pub writeMask: u32, pub reference: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubmitInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub waitSemaphoreCount: u32, pub pWaitSemaphores: *const VkSemaphore, pub pWaitDstStageMask: *const VkPipelineStageFlags, pub commandBufferCount: u32, pub pCommandBuffers: *const VkCommandBuffer, pub signalSemaphoreCount: u32, pub pSignalSemaphores: *const VkSemaphore }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubmitInfo2 { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkSubmitFlags, pub waitSemaphoreInfoCount: u32, pub pWaitSemaphoreInfos: *const VkSemaphoreSubmitInfo, pub commandBufferInfoCount: u32, pub pCommandBufferInfos: *const VkCommandBufferSubmitInfo, pub signalSemaphoreInfoCount: u32, pub pSignalSemaphoreInfos: *const VkSemaphoreSubmitInfo }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubpassBeginInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub contents: VkSubpassContents }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubpassDependency { pub srcSubpass: u32, pub dstSubpass: u32, pub srcStageMask: VkPipelineStageFlags, pub dstStageMask: VkPipelineStageFlags, pub srcAccessMask: VkAccessFlags, pub dstAccessMask: VkAccessFlags, pub dependencyFlags: VkDependencyFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubpassDependency2 { pub sType: VkStructureType, pub pNext: *const c_void, pub srcSubpass: u32, pub dstSubpass: u32, pub srcStageMask: VkPipelineStageFlags, pub dstStageMask: VkPipelineStageFlags, pub srcAccessMask: VkAccessFlags, pub dstAccessMask: VkAccessFlags, pub dependencyFlags: VkDependencyFlags, pub viewOffset: i32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubpassDescription { pub flags: VkSubpassDescriptionFlags, pub pipelineBindPoint: VkPipelineBindPoint, pub inputAttachmentCount: u32, pub pInputAttachments: *const VkAttachmentReference, pub colorAttachmentCount: u32, pub pColorAttachments: *const VkAttachmentReference, pub pResolveAttachments: *const VkAttachmentReference, pub pDepthStencilAttachment: *const VkAttachmentReference, pub preserveAttachmentCount: u32, pub pPreserveAttachments: *const u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubpassDescription2 { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkSubpassDescriptionFlags, pub pipelineBindPoint: VkPipelineBindPoint, pub viewMask: u32, pub inputAttachmentCount: u32, pub pInputAttachments: *const VkAttachmentReference2, pub colorAttachmentCount: u32, pub pColorAttachments: *const VkAttachmentReference2, pub pResolveAttachments: *const VkAttachmentReference2, pub pDepthStencilAttachment: *const VkAttachmentReference2, pub preserveAttachmentCount: u32, pub pPreserveAttachments: *const u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubpassDescriptionDepthStencilResolve { pub sType: VkStructureType, pub pNext: *const c_void, pub depthResolveMode: VkResolveModeFlagBits, pub stencilResolveMode: VkResolveModeFlagBits, pub pDepthStencilResolveAttachment: *const VkAttachmentReference2 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubpassEndInfo { pub sType: VkStructureType, pub pNext: *const c_void }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubresourceLayout { pub offset: VkDeviceSize, pub size: VkDeviceSize, pub rowPitch: VkDeviceSize, pub arrayPitch: VkDeviceSize, pub depthPitch: VkDeviceSize }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSubresourceLayout2 { pub sType: VkStructureType, pub pNext: *mut c_void, pub subresourceLayout: VkSubresourceLayout }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSurfaceCapabilities2KHR { pub sType: VkStructureType, pub pNext: *mut c_void, pub surfaceCapabilities: VkSurfaceCapabilitiesKHR }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSurfaceCapabilitiesKHR { pub minImageCount: u32, pub maxImageCount: u32, pub currentExtent: VkExtent2D, pub minImageExtent: VkExtent2D, pub maxImageExtent: VkExtent2D, pub maxImageArrayLayers: u32, pub supportedTransforms: VkSurfaceTransformFlagsKHR, pub currentTransform: VkSurfaceTransformFlagBitsKHR, pub supportedCompositeAlpha: VkCompositeAlphaFlagsKHR, pub supportedUsageFlags: VkImageUsageFlags }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSurfaceFormat2KHR { pub sType: VkStructureType, pub pNext: *mut c_void, pub surfaceFormat: VkSurfaceFormatKHR }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSurfaceFormatKHR { pub format: VkFormat, pub colorSpace: VkColorSpaceKHR }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkSwapchainCreateInfoKHR { pub sType: VkStructureType, pub pNext: *const c_void, pub flags: VkSwapchainCreateFlagsKHR, pub surface: VkSurfaceKHR, pub minImageCount: u32, pub imageFormat: VkFormat, pub imageColorSpace: VkColorSpaceKHR, pub imageExtent: VkExtent2D, pub imageArrayLayers: u32, pub imageUsage: VkImageUsageFlags, pub imageSharingMode: VkSharingMode, pub queueFamilyIndexCount: u32, pub pQueueFamilyIndices: *const u32, pub preTransform: VkSurfaceTransformFlagBitsKHR, pub compositeAlpha: VkCompositeAlphaFlagBitsKHR, pub presentMode: VkPresentModeKHR, pub clipped: VkBool32, pub oldSwapchain: VkSwapchainKHR }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkTimelineSemaphoreSubmitInfo { pub sType: VkStructureType, pub pNext: *const c_void, pub waitSemaphoreValueCount: u32, pub pWaitSemaphoreValues: *const u64, pub signalSemaphoreValueCount: u32, pub pSignalSemaphoreValues: *const u64 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkVertexInputAttributeDescription { pub location: u32, pub binding: u32, pub format: VkFormat, pub offset: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkVertexInputBindingDescription { pub binding: u32, pub stride: u32, pub inputRate: VkVertexInputRate }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkVertexInputBindingDivisorDescription { pub binding: u32, pub divisor: u32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkViewport { pub x: f32, pub y: f32, pub width: f32, pub height: f32, pub minDepth: f32, pub maxDepth: f32 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VkWriteDescriptorSet { pub sType: VkStructureType, pub pNext: *const c_void, pub dstSet: VkDescriptorSet, pub dstBinding: u32, pub dstArrayElement: u32, pub descriptorCount: u32, pub descriptorType: VkDescriptorType, pub pImageInfo: *const VkDescriptorImageInfo, pub pBufferInfo: *const VkDescriptorBufferInfo, pub pTexelBufferView: *const VkBufferView }
#[repr(C)]
#[derive(Clone, Copy)]
pub union VkClearColorValue { pub float32: [f32; 4], pub int32: [i32; 4], pub uint32: [u32; 4] }
#[repr(C)]
#[derive(Clone, Copy)]
pub union VkClearValue { pub color: VkClearColorValue, pub depthStencil: VkClearDepthStencilValue }
pub type PFN_vkAcquireNextImage2KHR = unsafe extern "system" fn(device: VkDevice, pAcquireInfo: *const VkAcquireNextImageInfoKHR, pImageIndex: *mut u32) -> VkResult;
pub type PFN_vkAcquireNextImageKHR = unsafe extern "system" fn(device: VkDevice, swapchain: VkSwapchainKHR, timeout: u64, semaphore: VkSemaphore, fence: VkFence, pImageIndex: *mut u32) -> VkResult;
pub type PFN_vkAllocateCommandBuffers = unsafe extern "system" fn(device: VkDevice, pAllocateInfo: *const VkCommandBufferAllocateInfo, pCommandBuffers: *mut VkCommandBuffer) -> VkResult;
pub type PFN_vkAllocateDescriptorSets = unsafe extern "system" fn(device: VkDevice, pAllocateInfo: *const VkDescriptorSetAllocateInfo, pDescriptorSets: *mut VkDescriptorSet) -> VkResult;
pub type PFN_vkAllocateMemory = unsafe extern "system" fn(device: VkDevice, pAllocateInfo: *const VkMemoryAllocateInfo, pAllocator: *const VkAllocationCallbacks, pMemory: *mut VkDeviceMemory) -> VkResult;
pub type PFN_vkBeginCommandBuffer = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pBeginInfo: *const VkCommandBufferBeginInfo) -> VkResult;
pub type PFN_vkBindBufferMemory = unsafe extern "system" fn(device: VkDevice, buffer: VkBuffer, memory: VkDeviceMemory, memoryOffset: VkDeviceSize) -> VkResult;
pub type PFN_vkBindBufferMemory2 = unsafe extern "system" fn(device: VkDevice, bindInfoCount: u32, pBindInfos: *const VkBindBufferMemoryInfo) -> VkResult;
pub type PFN_vkBindImageMemory = unsafe extern "system" fn(device: VkDevice, image: VkImage, memory: VkDeviceMemory, memoryOffset: VkDeviceSize) -> VkResult;
pub type PFN_vkBindImageMemory2 = unsafe extern "system" fn(device: VkDevice, bindInfoCount: u32, pBindInfos: *const VkBindImageMemoryInfo) -> VkResult;
pub type PFN_vkCmdBeginConditionalRenderingEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pConditionalRenderingBegin: *const VkConditionalRenderingBeginInfoEXT);
pub type PFN_vkCmdBeginQuery = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, queryPool: VkQueryPool, query: u32, flags: VkQueryControlFlags);
pub type PFN_vkCmdBeginQueryIndexedEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, queryPool: VkQueryPool, query: u32, flags: VkQueryControlFlags, index: u32);
pub type PFN_vkCmdBeginRenderPass = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pRenderPassBegin: *const VkRenderPassBeginInfo, contents: VkSubpassContents);
pub type PFN_vkCmdBeginRenderPass2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pRenderPassBegin: *const VkRenderPassBeginInfo, pSubpassBeginInfo: *const VkSubpassBeginInfo);
pub type PFN_vkCmdBeginRendering = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pRenderingInfo: *const VkRenderingInfo);
pub type PFN_vkCmdBeginTransformFeedbackEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, firstCounterBuffer: u32, counterBufferCount: u32, pCounterBuffers: *const VkBuffer, pCounterBufferOffsets: *const VkDeviceSize);
pub type PFN_vkCmdBindDescriptorSets = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pipelineBindPoint: VkPipelineBindPoint, layout: VkPipelineLayout, firstSet: u32, descriptorSetCount: u32, pDescriptorSets: *const VkDescriptorSet, dynamicOffsetCount: u32, pDynamicOffsets: *const u32);
pub type PFN_vkCmdBindDescriptorSets2KHR = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pBindDescriptorSetsInfo: *const VkBindDescriptorSetsInfo);
pub type PFN_vkCmdBindIndexBuffer = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, buffer: VkBuffer, offset: VkDeviceSize, indexType: VkIndexType);
pub type PFN_vkCmdBindIndexBuffer2KHR = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, buffer: VkBuffer, offset: VkDeviceSize, size: VkDeviceSize, indexType: VkIndexType);
pub type PFN_vkCmdBindPipeline = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pipelineBindPoint: VkPipelineBindPoint, pipeline: VkPipeline);
pub type PFN_vkCmdBindTransformFeedbackBuffersEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, firstBinding: u32, bindingCount: u32, pBuffers: *const VkBuffer, pOffsets: *const VkDeviceSize, pSizes: *const VkDeviceSize);
pub type PFN_vkCmdBindVertexBuffers = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, firstBinding: u32, bindingCount: u32, pBuffers: *const VkBuffer, pOffsets: *const VkDeviceSize);
pub type PFN_vkCmdBindVertexBuffers2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, firstBinding: u32, bindingCount: u32, pBuffers: *const VkBuffer, pOffsets: *const VkDeviceSize, pSizes: *const VkDeviceSize, pStrides: *const VkDeviceSize);
pub type PFN_vkCmdBlitImage = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, srcImage: VkImage, srcImageLayout: VkImageLayout, dstImage: VkImage, dstImageLayout: VkImageLayout, regionCount: u32, pRegions: *const VkImageBlit, filter: VkFilter);
pub type PFN_vkCmdBlitImage2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pBlitImageInfo: *const VkBlitImageInfo2);
pub type PFN_vkCmdClearAttachments = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, attachmentCount: u32, pAttachments: *const VkClearAttachment, rectCount: u32, pRects: *const VkClearRect);
pub type PFN_vkCmdClearColorImage = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, image: VkImage, imageLayout: VkImageLayout, pColor: *const VkClearColorValue, rangeCount: u32, pRanges: *const VkImageSubresourceRange);
pub type PFN_vkCmdClearDepthStencilImage = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, image: VkImage, imageLayout: VkImageLayout, pDepthStencil: *const VkClearDepthStencilValue, rangeCount: u32, pRanges: *const VkImageSubresourceRange);
pub type PFN_vkCmdCopyBuffer = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, srcBuffer: VkBuffer, dstBuffer: VkBuffer, regionCount: u32, pRegions: *const VkBufferCopy);
pub type PFN_vkCmdCopyBuffer2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pCopyBufferInfo: *const VkCopyBufferInfo2);
pub type PFN_vkCmdCopyBufferToImage = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, srcBuffer: VkBuffer, dstImage: VkImage, dstImageLayout: VkImageLayout, regionCount: u32, pRegions: *const VkBufferImageCopy);
pub type PFN_vkCmdCopyBufferToImage2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pCopyBufferToImageInfo: *const VkCopyBufferToImageInfo2);
pub type PFN_vkCmdCopyImage = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, srcImage: VkImage, srcImageLayout: VkImageLayout, dstImage: VkImage, dstImageLayout: VkImageLayout, regionCount: u32, pRegions: *const VkImageCopy);
pub type PFN_vkCmdCopyImage2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pCopyImageInfo: *const VkCopyImageInfo2);
pub type PFN_vkCmdCopyImageToBuffer = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, srcImage: VkImage, srcImageLayout: VkImageLayout, dstBuffer: VkBuffer, regionCount: u32, pRegions: *const VkBufferImageCopy);
pub type PFN_vkCmdCopyImageToBuffer2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pCopyImageToBufferInfo: *const VkCopyImageToBufferInfo2);
pub type PFN_vkCmdCopyQueryPoolResults = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, queryPool: VkQueryPool, firstQuery: u32, queryCount: u32, dstBuffer: VkBuffer, dstOffset: VkDeviceSize, stride: VkDeviceSize, flags: VkQueryResultFlags);
pub type PFN_vkCmdDispatch = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, groupCountX: u32, groupCountY: u32, groupCountZ: u32);
pub type PFN_vkCmdDispatchBase = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, baseGroupX: u32, baseGroupY: u32, baseGroupZ: u32, groupCountX: u32, groupCountY: u32, groupCountZ: u32);
pub type PFN_vkCmdDispatchIndirect = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, buffer: VkBuffer, offset: VkDeviceSize);
pub type PFN_vkCmdDraw = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, vertexCount: u32, instanceCount: u32, firstVertex: u32, firstInstance: u32);
pub type PFN_vkCmdDrawIndexed = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, indexCount: u32, instanceCount: u32, firstIndex: u32, vertexOffset: i32, firstInstance: u32);
pub type PFN_vkCmdDrawIndexedIndirect = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, buffer: VkBuffer, offset: VkDeviceSize, drawCount: u32, stride: u32);
pub type PFN_vkCmdDrawIndexedIndirectCount = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, buffer: VkBuffer, offset: VkDeviceSize, countBuffer: VkBuffer, countBufferOffset: VkDeviceSize, maxDrawCount: u32, stride: u32);
pub type PFN_vkCmdDrawIndirect = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, buffer: VkBuffer, offset: VkDeviceSize, drawCount: u32, stride: u32);
pub type PFN_vkCmdDrawIndirectByteCountEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, instanceCount: u32, firstInstance: u32, counterBuffer: VkBuffer, counterBufferOffset: VkDeviceSize, counterOffset: u32, vertexStride: u32);
pub type PFN_vkCmdDrawIndirectCount = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, buffer: VkBuffer, offset: VkDeviceSize, countBuffer: VkBuffer, countBufferOffset: VkDeviceSize, maxDrawCount: u32, stride: u32);
pub type PFN_vkCmdEndConditionalRenderingEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer);
pub type PFN_vkCmdEndQuery = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, queryPool: VkQueryPool, query: u32);
pub type PFN_vkCmdEndQueryIndexedEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, queryPool: VkQueryPool, query: u32, index: u32);
pub type PFN_vkCmdEndRenderPass = unsafe extern "system" fn(commandBuffer: VkCommandBuffer);
pub type PFN_vkCmdEndRenderPass2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pSubpassEndInfo: *const VkSubpassEndInfo);
pub type PFN_vkCmdEndRendering = unsafe extern "system" fn(commandBuffer: VkCommandBuffer);
pub type PFN_vkCmdEndTransformFeedbackEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, firstCounterBuffer: u32, counterBufferCount: u32, pCounterBuffers: *const VkBuffer, pCounterBufferOffsets: *const VkDeviceSize);
pub type PFN_vkCmdExecuteCommands = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, commandBufferCount: u32, pCommandBuffers: *const VkCommandBuffer);
pub type PFN_vkCmdFillBuffer = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, dstBuffer: VkBuffer, dstOffset: VkDeviceSize, size: VkDeviceSize, data: u32);
pub type PFN_vkCmdNextSubpass = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, contents: VkSubpassContents);
pub type PFN_vkCmdNextSubpass2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pSubpassBeginInfo: *const VkSubpassBeginInfo, pSubpassEndInfo: *const VkSubpassEndInfo);
pub type PFN_vkCmdPipelineBarrier = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, srcStageMask: VkPipelineStageFlags, dstStageMask: VkPipelineStageFlags, dependencyFlags: VkDependencyFlags, memoryBarrierCount: u32, pMemoryBarriers: *const VkMemoryBarrier, bufferMemoryBarrierCount: u32, pBufferMemoryBarriers: *const VkBufferMemoryBarrier, imageMemoryBarrierCount: u32, pImageMemoryBarriers: *const VkImageMemoryBarrier);
pub type PFN_vkCmdPipelineBarrier2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pDependencyInfo: *const VkDependencyInfo);
pub type PFN_vkCmdPushConstants = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, layout: VkPipelineLayout, stageFlags: VkShaderStageFlags, offset: u32, size: u32, pValues: *const c_void);
pub type PFN_vkCmdPushConstants2KHR = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pPushConstantsInfo: *const VkPushConstantsInfo);
pub type PFN_vkCmdPushDescriptorSet2KHR = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pPushDescriptorSetInfo: *const VkPushDescriptorSetInfo);
pub type PFN_vkCmdPushDescriptorSetKHR = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pipelineBindPoint: VkPipelineBindPoint, layout: VkPipelineLayout, set: u32, descriptorWriteCount: u32, pDescriptorWrites: *const VkWriteDescriptorSet);
pub type PFN_vkCmdPushDescriptorSetWithTemplate2KHR = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pPushDescriptorSetWithTemplateInfo: *const VkPushDescriptorSetWithTemplateInfo);
pub type PFN_vkCmdPushDescriptorSetWithTemplateKHR = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, descriptorUpdateTemplate: VkDescriptorUpdateTemplate, layout: VkPipelineLayout, set: u32, pData: *const c_void);
pub type PFN_vkCmdResetEvent = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, event: VkEvent, stageMask: VkPipelineStageFlags);
pub type PFN_vkCmdResetEvent2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, event: VkEvent, stageMask: VkPipelineStageFlags2);
pub type PFN_vkCmdResetQueryPool = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, queryPool: VkQueryPool, firstQuery: u32, queryCount: u32);
pub type PFN_vkCmdResolveImage = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, srcImage: VkImage, srcImageLayout: VkImageLayout, dstImage: VkImage, dstImageLayout: VkImageLayout, regionCount: u32, pRegions: *const VkImageResolve);
pub type PFN_vkCmdResolveImage2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pResolveImageInfo: *const VkResolveImageInfo2);
pub type PFN_vkCmdSetAlphaToCoverageEnableEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, alphaToCoverageEnable: VkBool32);
pub type PFN_vkCmdSetAlphaToOneEnableEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, alphaToOneEnable: VkBool32);
pub type PFN_vkCmdSetBlendConstants = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, blendConstants: *const [f32; 4]);
pub type PFN_vkCmdSetColorBlendEnableEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, firstAttachment: u32, attachmentCount: u32, pColorBlendEnables: *const VkBool32);
pub type PFN_vkCmdSetColorBlendEquationEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, firstAttachment: u32, attachmentCount: u32, pColorBlendEquations: *const VkColorBlendEquationEXT);
pub type PFN_vkCmdSetColorWriteMaskEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, firstAttachment: u32, attachmentCount: u32, pColorWriteMasks: *const VkColorComponentFlags);
pub type PFN_vkCmdSetCullMode = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, cullMode: VkCullModeFlags);
pub type PFN_vkCmdSetDepthBias = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, depthBiasConstantFactor: f32, depthBiasClamp: f32, depthBiasSlopeFactor: f32);
pub type PFN_vkCmdSetDepthBiasEnable = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, depthBiasEnable: VkBool32);
pub type PFN_vkCmdSetDepthBounds = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, minDepthBounds: f32, maxDepthBounds: f32);
pub type PFN_vkCmdSetDepthBoundsTestEnable = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, depthBoundsTestEnable: VkBool32);
pub type PFN_vkCmdSetDepthClampEnableEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, depthClampEnable: VkBool32);
pub type PFN_vkCmdSetDepthClipEnableEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, depthClipEnable: VkBool32);
pub type PFN_vkCmdSetDepthClipNegativeOneToOneEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, negativeOneToOne: VkBool32);
pub type PFN_vkCmdSetDepthCompareOp = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, depthCompareOp: VkCompareOp);
pub type PFN_vkCmdSetDepthTestEnable = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, depthTestEnable: VkBool32);
pub type PFN_vkCmdSetDepthWriteEnable = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, depthWriteEnable: VkBool32);
pub type PFN_vkCmdSetEvent = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, event: VkEvent, stageMask: VkPipelineStageFlags);
pub type PFN_vkCmdSetEvent2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, event: VkEvent, pDependencyInfo: *const VkDependencyInfo);
pub type PFN_vkCmdSetFrontFace = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, frontFace: VkFrontFace);
pub type PFN_vkCmdSetLineRasterizationModeEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, lineRasterizationMode: VkLineRasterizationModeEXT);
pub type PFN_vkCmdSetLineStippleEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, lineStippleFactor: u32, lineStipplePattern: u16);
pub type PFN_vkCmdSetLineStippleEnableEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, stippledLineEnable: VkBool32);
pub type PFN_vkCmdSetLineWidth = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, lineWidth: f32);
pub type PFN_vkCmdSetLogicOpEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, logicOp: VkLogicOp);
pub type PFN_vkCmdSetLogicOpEnableEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, logicOpEnable: VkBool32);
pub type PFN_vkCmdSetPolygonModeEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, polygonMode: VkPolygonMode);
pub type PFN_vkCmdSetPrimitiveRestartEnable = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, primitiveRestartEnable: VkBool32);
pub type PFN_vkCmdSetPrimitiveTopology = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, primitiveTopology: VkPrimitiveTopology);
pub type PFN_vkCmdSetProvokingVertexModeEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, provokingVertexMode: VkProvokingVertexModeEXT);
pub type PFN_vkCmdSetRasterizationSamplesEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, rasterizationSamples: VkSampleCountFlagBits);
pub type PFN_vkCmdSetRasterizerDiscardEnable = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, rasterizerDiscardEnable: VkBool32);
pub type PFN_vkCmdSetSampleMaskEXT = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, samples: VkSampleCountFlagBits, pSampleMask: *const VkSampleMask);
pub type PFN_vkCmdSetScissor = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, firstScissor: u32, scissorCount: u32, pScissors: *const VkRect2D);
pub type PFN_vkCmdSetScissorWithCount = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, scissorCount: u32, pScissors: *const VkRect2D);
pub type PFN_vkCmdSetStencilCompareMask = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, faceMask: VkStencilFaceFlags, compareMask: u32);
pub type PFN_vkCmdSetStencilOp = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, faceMask: VkStencilFaceFlags, failOp: VkStencilOp, passOp: VkStencilOp, depthFailOp: VkStencilOp, compareOp: VkCompareOp);
pub type PFN_vkCmdSetStencilReference = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, faceMask: VkStencilFaceFlags, reference: u32);
pub type PFN_vkCmdSetStencilTestEnable = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, stencilTestEnable: VkBool32);
pub type PFN_vkCmdSetStencilWriteMask = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, faceMask: VkStencilFaceFlags, writeMask: u32);
pub type PFN_vkCmdSetViewport = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, firstViewport: u32, viewportCount: u32, pViewports: *const VkViewport);
pub type PFN_vkCmdSetViewportWithCount = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, viewportCount: u32, pViewports: *const VkViewport);
pub type PFN_vkCmdUpdateBuffer = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, dstBuffer: VkBuffer, dstOffset: VkDeviceSize, dataSize: VkDeviceSize, pData: *const c_void);
pub type PFN_vkCmdWaitEvents = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, eventCount: u32, pEvents: *const VkEvent, srcStageMask: VkPipelineStageFlags, dstStageMask: VkPipelineStageFlags, memoryBarrierCount: u32, pMemoryBarriers: *const VkMemoryBarrier, bufferMemoryBarrierCount: u32, pBufferMemoryBarriers: *const VkBufferMemoryBarrier, imageMemoryBarrierCount: u32, pImageMemoryBarriers: *const VkImageMemoryBarrier);
pub type PFN_vkCmdWaitEvents2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, eventCount: u32, pEvents: *const VkEvent, pDependencyInfos: *const VkDependencyInfo);
pub type PFN_vkCmdWriteTimestamp = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, pipelineStage: VkPipelineStageFlagBits, queryPool: VkQueryPool, query: u32);
pub type PFN_vkCmdWriteTimestamp2 = unsafe extern "system" fn(commandBuffer: VkCommandBuffer, stage: VkPipelineStageFlags2, queryPool: VkQueryPool, query: u32);
pub type PFN_vkCreateBuffer = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkBufferCreateInfo, pAllocator: *const VkAllocationCallbacks, pBuffer: *mut VkBuffer) -> VkResult;
pub type PFN_vkCreateBufferView = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkBufferViewCreateInfo, pAllocator: *const VkAllocationCallbacks, pView: *mut VkBufferView) -> VkResult;
pub type PFN_vkCreateCommandPool = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkCommandPoolCreateInfo, pAllocator: *const VkAllocationCallbacks, pCommandPool: *mut VkCommandPool) -> VkResult;
pub type PFN_vkCreateComputePipelines = unsafe extern "system" fn(device: VkDevice, pipelineCache: VkPipelineCache, createInfoCount: u32, pCreateInfos: *const VkComputePipelineCreateInfo, pAllocator: *const VkAllocationCallbacks, pPipelines: *mut VkPipeline) -> VkResult;
pub type PFN_vkCreateDescriptorPool = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkDescriptorPoolCreateInfo, pAllocator: *const VkAllocationCallbacks, pDescriptorPool: *mut VkDescriptorPool) -> VkResult;
pub type PFN_vkCreateDescriptorSetLayout = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkDescriptorSetLayoutCreateInfo, pAllocator: *const VkAllocationCallbacks, pSetLayout: *mut VkDescriptorSetLayout) -> VkResult;
pub type PFN_vkCreateDescriptorUpdateTemplate = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkDescriptorUpdateTemplateCreateInfo, pAllocator: *const VkAllocationCallbacks, pDescriptorUpdateTemplate: *mut VkDescriptorUpdateTemplate) -> VkResult;
pub type PFN_vkCreateDevice = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pCreateInfo: *const VkDeviceCreateInfo, pAllocator: *const VkAllocationCallbacks, pDevice: *mut VkDevice) -> VkResult;
pub type PFN_vkCreateEvent = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkEventCreateInfo, pAllocator: *const VkAllocationCallbacks, pEvent: *mut VkEvent) -> VkResult;
pub type PFN_vkCreateFence = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkFenceCreateInfo, pAllocator: *const VkAllocationCallbacks, pFence: *mut VkFence) -> VkResult;
pub type PFN_vkCreateFramebuffer = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkFramebufferCreateInfo, pAllocator: *const VkAllocationCallbacks, pFramebuffer: *mut VkFramebuffer) -> VkResult;
pub type PFN_vkCreateGraphicsPipelines = unsafe extern "system" fn(device: VkDevice, pipelineCache: VkPipelineCache, createInfoCount: u32, pCreateInfos: *const VkGraphicsPipelineCreateInfo, pAllocator: *const VkAllocationCallbacks, pPipelines: *mut VkPipeline) -> VkResult;
pub type PFN_vkCreateImage = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkImageCreateInfo, pAllocator: *const VkAllocationCallbacks, pImage: *mut VkImage) -> VkResult;
pub type PFN_vkCreateImageView = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkImageViewCreateInfo, pAllocator: *const VkAllocationCallbacks, pView: *mut VkImageView) -> VkResult;
pub type PFN_vkCreateInstance = unsafe extern "system" fn(pCreateInfo: *const VkInstanceCreateInfo, pAllocator: *const VkAllocationCallbacks, pInstance: *mut VkInstance) -> VkResult;
pub type PFN_vkCreatePipelineCache = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkPipelineCacheCreateInfo, pAllocator: *const VkAllocationCallbacks, pPipelineCache: *mut VkPipelineCache) -> VkResult;
pub type PFN_vkCreatePipelineLayout = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkPipelineLayoutCreateInfo, pAllocator: *const VkAllocationCallbacks, pPipelineLayout: *mut VkPipelineLayout) -> VkResult;
pub type PFN_vkCreatePrivateDataSlot = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkPrivateDataSlotCreateInfo, pAllocator: *const VkAllocationCallbacks, pPrivateDataSlot: *mut VkPrivateDataSlot) -> VkResult;
pub type PFN_vkCreateQueryPool = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkQueryPoolCreateInfo, pAllocator: *const VkAllocationCallbacks, pQueryPool: *mut VkQueryPool) -> VkResult;
pub type PFN_vkCreateRenderPass = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkRenderPassCreateInfo, pAllocator: *const VkAllocationCallbacks, pRenderPass: *mut VkRenderPass) -> VkResult;
pub type PFN_vkCreateRenderPass2 = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkRenderPassCreateInfo2, pAllocator: *const VkAllocationCallbacks, pRenderPass: *mut VkRenderPass) -> VkResult;
pub type PFN_vkCreateSampler = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkSamplerCreateInfo, pAllocator: *const VkAllocationCallbacks, pSampler: *mut VkSampler) -> VkResult;
pub type PFN_vkCreateSemaphore = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkSemaphoreCreateInfo, pAllocator: *const VkAllocationCallbacks, pSemaphore: *mut VkSemaphore) -> VkResult;
pub type PFN_vkCreateShaderModule = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkShaderModuleCreateInfo, pAllocator: *const VkAllocationCallbacks, pShaderModule: *mut VkShaderModule) -> VkResult;
pub type PFN_vkCreateSwapchainKHR = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkSwapchainCreateInfoKHR, pAllocator: *const VkAllocationCallbacks, pSwapchain: *mut VkSwapchainKHR) -> VkResult;
pub type PFN_vkDestroyBuffer = unsafe extern "system" fn(device: VkDevice, buffer: VkBuffer, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyBufferView = unsafe extern "system" fn(device: VkDevice, bufferView: VkBufferView, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyCommandPool = unsafe extern "system" fn(device: VkDevice, commandPool: VkCommandPool, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyDescriptorPool = unsafe extern "system" fn(device: VkDevice, descriptorPool: VkDescriptorPool, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyDescriptorSetLayout = unsafe extern "system" fn(device: VkDevice, descriptorSetLayout: VkDescriptorSetLayout, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyDescriptorUpdateTemplate = unsafe extern "system" fn(device: VkDevice, descriptorUpdateTemplate: VkDescriptorUpdateTemplate, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyDevice = unsafe extern "system" fn(device: VkDevice, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyEvent = unsafe extern "system" fn(device: VkDevice, event: VkEvent, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyFence = unsafe extern "system" fn(device: VkDevice, fence: VkFence, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyFramebuffer = unsafe extern "system" fn(device: VkDevice, framebuffer: VkFramebuffer, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyImage = unsafe extern "system" fn(device: VkDevice, image: VkImage, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyImageView = unsafe extern "system" fn(device: VkDevice, imageView: VkImageView, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyInstance = unsafe extern "system" fn(instance: VkInstance, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyPipeline = unsafe extern "system" fn(device: VkDevice, pipeline: VkPipeline, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyPipelineCache = unsafe extern "system" fn(device: VkDevice, pipelineCache: VkPipelineCache, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyPipelineLayout = unsafe extern "system" fn(device: VkDevice, pipelineLayout: VkPipelineLayout, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyPrivateDataSlot = unsafe extern "system" fn(device: VkDevice, privateDataSlot: VkPrivateDataSlot, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyQueryPool = unsafe extern "system" fn(device: VkDevice, queryPool: VkQueryPool, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyRenderPass = unsafe extern "system" fn(device: VkDevice, renderPass: VkRenderPass, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroySampler = unsafe extern "system" fn(device: VkDevice, sampler: VkSampler, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroySemaphore = unsafe extern "system" fn(device: VkDevice, semaphore: VkSemaphore, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroyShaderModule = unsafe extern "system" fn(device: VkDevice, shaderModule: VkShaderModule, pAllocator: *const VkAllocationCallbacks);
pub type PFN_vkDestroySwapchainKHR = unsafe extern "system" fn(device: VkDevice, swapchain: VkSwapchainKHR, pAllocator: *const VkAllocationCallbacks);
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
pub type PFN_vkGetCalibratedTimestampsKHR = unsafe extern "system" fn(device: VkDevice, timestampCount: u32, pTimestampInfos: *const VkCalibratedTimestampInfoKHR, pTimestamps: *mut u64, pMaxDeviation: *mut u64) -> VkResult;
pub type PFN_vkGetDescriptorSetLayoutSupport = unsafe extern "system" fn(device: VkDevice, pCreateInfo: *const VkDescriptorSetLayoutCreateInfo, pSupport: *mut VkDescriptorSetLayoutSupport);
pub type PFN_vkGetDeviceBufferMemoryRequirements = unsafe extern "system" fn(device: VkDevice, pInfo: *const VkDeviceBufferMemoryRequirements, pMemoryRequirements: *mut VkMemoryRequirements2);
pub type PFN_vkGetDeviceGroupPeerMemoryFeatures = unsafe extern "system" fn(device: VkDevice, heapIndex: u32, localDeviceIndex: u32, remoteDeviceIndex: u32, pPeerMemoryFeatures: *mut VkPeerMemoryFeatureFlags);
pub type PFN_vkGetDeviceGroupPresentCapabilitiesKHR = unsafe extern "system" fn(device: VkDevice, pDeviceGroupPresentCapabilities: *mut VkDeviceGroupPresentCapabilitiesKHR) -> VkResult;
pub type PFN_vkGetDeviceGroupSurfacePresentModesKHR = unsafe extern "system" fn(device: VkDevice, surface: VkSurfaceKHR, pModes: *mut VkDeviceGroupPresentModeFlagsKHR) -> VkResult;
pub type PFN_vkGetDeviceImageMemoryRequirements = unsafe extern "system" fn(device: VkDevice, pInfo: *const VkDeviceImageMemoryRequirements, pMemoryRequirements: *mut VkMemoryRequirements2);
pub type PFN_vkGetDeviceImageSparseMemoryRequirements = unsafe extern "system" fn(device: VkDevice, pInfo: *const VkDeviceImageMemoryRequirements, pSparseMemoryRequirementCount: *mut u32, pSparseMemoryRequirements: *mut VkSparseImageMemoryRequirements2);
pub type PFN_vkGetDeviceImageSubresourceLayoutKHR = unsafe extern "system" fn(device: VkDevice, pInfo: *const VkDeviceImageSubresourceInfo, pLayout: *mut VkSubresourceLayout2);
pub type PFN_vkGetDeviceMemoryCommitment = unsafe extern "system" fn(device: VkDevice, memory: VkDeviceMemory, pCommittedMemoryInBytes: *mut VkDeviceSize);
pub type PFN_vkGetDeviceMemoryOpaqueCaptureAddress = unsafe extern "system" fn(device: VkDevice, pInfo: *const VkDeviceMemoryOpaqueCaptureAddressInfo) -> u64;
pub type PFN_vkGetDeviceProcAddr = unsafe extern "system" fn(device: VkDevice, pName: *const c_char) -> PFN_vkVoidFunction;
pub type PFN_vkGetDeviceQueue = unsafe extern "system" fn(device: VkDevice, queueFamilyIndex: u32, queueIndex: u32, pQueue: *mut VkQueue);
pub type PFN_vkGetDeviceQueue2 = unsafe extern "system" fn(device: VkDevice, pQueueInfo: *const VkDeviceQueueInfo2, pQueue: *mut VkQueue);
pub type PFN_vkGetEventStatus = unsafe extern "system" fn(device: VkDevice, event: VkEvent) -> VkResult;
pub type PFN_vkGetFenceStatus = unsafe extern "system" fn(device: VkDevice, fence: VkFence) -> VkResult;
pub type PFN_vkGetImageMemoryRequirements = unsafe extern "system" fn(device: VkDevice, image: VkImage, pMemoryRequirements: *mut VkMemoryRequirements);
pub type PFN_vkGetImageMemoryRequirements2 = unsafe extern "system" fn(device: VkDevice, pInfo: *const VkImageMemoryRequirementsInfo2, pMemoryRequirements: *mut VkMemoryRequirements2);
pub type PFN_vkGetImageSparseMemoryRequirements = unsafe extern "system" fn(device: VkDevice, image: VkImage, pSparseMemoryRequirementCount: *mut u32, pSparseMemoryRequirements: *mut VkSparseImageMemoryRequirements);
pub type PFN_vkGetImageSparseMemoryRequirements2 = unsafe extern "system" fn(device: VkDevice, pInfo: *const VkImageSparseMemoryRequirementsInfo2, pSparseMemoryRequirementCount: *mut u32, pSparseMemoryRequirements: *mut VkSparseImageMemoryRequirements2);
pub type PFN_vkGetImageSubresourceLayout = unsafe extern "system" fn(device: VkDevice, image: VkImage, pSubresource: *const VkImageSubresource, pLayout: *mut VkSubresourceLayout);
pub type PFN_vkGetImageSubresourceLayout2KHR = unsafe extern "system" fn(device: VkDevice, image: VkImage, pSubresource: *const VkImageSubresource2, pLayout: *mut VkSubresourceLayout2);
pub type PFN_vkGetInstanceProcAddr = unsafe extern "system" fn(instance: VkInstance, pName: *const c_char) -> PFN_vkVoidFunction;
pub type PFN_vkGetPhysicalDeviceCalibrateableTimeDomainsKHR = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pTimeDomainCount: *mut u32, pTimeDomains: *mut VkTimeDomainKHR) -> VkResult;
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
pub type PFN_vkGetPhysicalDevicePresentRectanglesKHR = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, surface: VkSurfaceKHR, pRectCount: *mut u32, pRects: *mut VkRect2D) -> VkResult;
pub type PFN_vkGetPhysicalDeviceProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pProperties: *mut VkPhysicalDeviceProperties);
pub type PFN_vkGetPhysicalDeviceProperties2 = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pProperties: *mut VkPhysicalDeviceProperties2);
pub type PFN_vkGetPhysicalDeviceQueueFamilyProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pQueueFamilyPropertyCount: *mut u32, pQueueFamilyProperties: *mut VkQueueFamilyProperties);
pub type PFN_vkGetPhysicalDeviceQueueFamilyProperties2 = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pQueueFamilyPropertyCount: *mut u32, pQueueFamilyProperties: *mut VkQueueFamilyProperties2);
pub type PFN_vkGetPhysicalDeviceSparseImageFormatProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, format: VkFormat, type_: VkImageType, samples: VkSampleCountFlagBits, usage: VkImageUsageFlags, tiling: VkImageTiling, pPropertyCount: *mut u32, pProperties: *mut VkSparseImageFormatProperties);
pub type PFN_vkGetPhysicalDeviceSparseImageFormatProperties2 = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pFormatInfo: *const VkPhysicalDeviceSparseImageFormatInfo2, pPropertyCount: *mut u32, pProperties: *mut VkSparseImageFormatProperties2);
pub type PFN_vkGetPhysicalDeviceSurfaceCapabilities2KHR = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pSurfaceInfo: *const VkPhysicalDeviceSurfaceInfo2KHR, pSurfaceCapabilities: *mut VkSurfaceCapabilities2KHR) -> VkResult;
pub type PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, surface: VkSurfaceKHR, pSurfaceCapabilities: *mut VkSurfaceCapabilitiesKHR) -> VkResult;
pub type PFN_vkGetPhysicalDeviceSurfaceFormats2KHR = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pSurfaceInfo: *const VkPhysicalDeviceSurfaceInfo2KHR, pSurfaceFormatCount: *mut u32, pSurfaceFormats: *mut VkSurfaceFormat2KHR) -> VkResult;
pub type PFN_vkGetPhysicalDeviceSurfaceFormatsKHR = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, surface: VkSurfaceKHR, pSurfaceFormatCount: *mut u32, pSurfaceFormats: *mut VkSurfaceFormatKHR) -> VkResult;
pub type PFN_vkGetPhysicalDeviceSurfacePresentModesKHR = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, surface: VkSurfaceKHR, pPresentModeCount: *mut u32, pPresentModes: *mut VkPresentModeKHR) -> VkResult;
pub type PFN_vkGetPhysicalDeviceSurfaceSupportKHR = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, queueFamilyIndex: u32, surface: VkSurfaceKHR, pSupported: *mut VkBool32) -> VkResult;
pub type PFN_vkGetPhysicalDeviceToolProperties = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, pToolCount: *mut u32, pToolProperties: *mut VkPhysicalDeviceToolProperties) -> VkResult;
pub type PFN_vkGetPhysicalDeviceWaylandPresentationSupportKHR = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, queueFamilyIndex: u32, display: *mut c_void) -> VkBool32;
pub type PFN_vkGetPhysicalDeviceXcbPresentationSupportKHR = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, queueFamilyIndex: u32, connection: *mut c_void, visual_id: u32) -> VkBool32;
pub type PFN_vkGetPhysicalDeviceXlibPresentationSupportKHR = unsafe extern "system" fn(physicalDevice: VkPhysicalDevice, queueFamilyIndex: u32, dpy: *mut c_void, visualID: c_ulong) -> VkBool32;
pub type PFN_vkGetPipelineCacheData = unsafe extern "system" fn(device: VkDevice, pipelineCache: VkPipelineCache, pDataSize: *mut usize, pData: *mut c_void) -> VkResult;
pub type PFN_vkGetPrivateData = unsafe extern "system" fn(device: VkDevice, objectType: VkObjectType, objectHandle: u64, privateDataSlot: VkPrivateDataSlot, pData: *mut u64);
pub type PFN_vkGetQueryPoolResults = unsafe extern "system" fn(device: VkDevice, queryPool: VkQueryPool, firstQuery: u32, queryCount: u32, dataSize: usize, pData: *mut c_void, stride: VkDeviceSize, flags: VkQueryResultFlags) -> VkResult;
pub type PFN_vkGetRenderAreaGranularity = unsafe extern "system" fn(device: VkDevice, renderPass: VkRenderPass, pGranularity: *mut VkExtent2D);
pub type PFN_vkGetRenderingAreaGranularityKHR = unsafe extern "system" fn(device: VkDevice, pRenderingAreaInfo: *const VkRenderingAreaInfo, pGranularity: *mut VkExtent2D);
pub type PFN_vkGetSemaphoreCounterValue = unsafe extern "system" fn(device: VkDevice, semaphore: VkSemaphore, pValue: *mut u64) -> VkResult;
pub type PFN_vkGetSwapchainImagesKHR = unsafe extern "system" fn(device: VkDevice, swapchain: VkSwapchainKHR, pSwapchainImageCount: *mut u32, pSwapchainImages: *mut VkImage) -> VkResult;
pub type PFN_vkInvalidateMappedMemoryRanges = unsafe extern "system" fn(device: VkDevice, memoryRangeCount: u32, pMemoryRanges: *const VkMappedMemoryRange) -> VkResult;
pub type PFN_vkMapMemory = unsafe extern "system" fn(device: VkDevice, memory: VkDeviceMemory, offset: VkDeviceSize, size: VkDeviceSize, flags: VkMemoryMapFlags, ppData: *mut *mut c_void) -> VkResult;
pub type PFN_vkMapMemory2KHR = unsafe extern "system" fn(device: VkDevice, pMemoryMapInfo: *const VkMemoryMapInfo, ppData: *mut *mut c_void) -> VkResult;
pub type PFN_vkMergePipelineCaches = unsafe extern "system" fn(device: VkDevice, dstCache: VkPipelineCache, srcCacheCount: u32, pSrcCaches: *const VkPipelineCache) -> VkResult;
pub type PFN_vkQueueBindSparse = unsafe extern "system" fn(queue: VkQueue, bindInfoCount: u32, pBindInfo: *const VkBindSparseInfo, fence: VkFence) -> VkResult;
pub type PFN_vkQueuePresentKHR = unsafe extern "system" fn(queue: VkQueue, pPresentInfo: *const VkPresentInfoKHR) -> VkResult;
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
pub type PFN_vkSetPrivateData = unsafe extern "system" fn(device: VkDevice, objectType: VkObjectType, objectHandle: u64, privateDataSlot: VkPrivateDataSlot, data: u64) -> VkResult;
pub type PFN_vkSignalSemaphore = unsafe extern "system" fn(device: VkDevice, pSignalInfo: *const VkSemaphoreSignalInfo) -> VkResult;
pub type PFN_vkTrimCommandPool = unsafe extern "system" fn(device: VkDevice, commandPool: VkCommandPool, flags: VkCommandPoolTrimFlags);
pub type PFN_vkUnmapMemory = unsafe extern "system" fn(device: VkDevice, memory: VkDeviceMemory);
pub type PFN_vkUnmapMemory2KHR = unsafe extern "system" fn(device: VkDevice, pMemoryUnmapInfo: *const VkMemoryUnmapInfo) -> VkResult;
pub type PFN_vkUpdateDescriptorSetWithTemplate = unsafe extern "system" fn(device: VkDevice, descriptorSet: VkDescriptorSet, descriptorUpdateTemplate: VkDescriptorUpdateTemplate, pData: *const c_void);
pub type PFN_vkUpdateDescriptorSets = unsafe extern "system" fn(device: VkDevice, descriptorWriteCount: u32, pDescriptorWrites: *const VkWriteDescriptorSet, descriptorCopyCount: u32, pDescriptorCopies: *const VkCopyDescriptorSet);
pub type PFN_vkWaitForFences = unsafe extern "system" fn(device: VkDevice, fenceCount: u32, pFences: *const VkFence, waitAll: VkBool32, timeout: u64) -> VkResult;
pub type PFN_vkWaitSemaphores = unsafe extern "system" fn(device: VkDevice, pWaitInfo: *const VkSemaphoreWaitInfo, timeout: u64) -> VkResult;
pub type Funzione = unsafe extern "system" fn();
/// Le nostre funzioni, in ordine di nome.
pub static COMANDI: &[(&str, Funzione)] = &[
    ("vkAcquireNextImage2KHR", unsafe { std::mem::transmute::<PFN_vkAcquireNextImage2KHR, Funzione>(crate::schermo::vkAcquireNextImage2KHR) }),
    ("vkAcquireNextImageKHR", unsafe { std::mem::transmute::<PFN_vkAcquireNextImageKHR, Funzione>(crate::schermo::vkAcquireNextImageKHR) }),
    ("vkAllocateCommandBuffers", unsafe { std::mem::transmute::<PFN_vkAllocateCommandBuffers, Funzione>(crate::comandi::vkAllocateCommandBuffers) }),
    ("vkAllocateDescriptorSets", unsafe { std::mem::transmute::<PFN_vkAllocateDescriptorSets, Funzione>(crate::legami::vkAllocateDescriptorSets) }),
    ("vkAllocateMemory", unsafe { std::mem::transmute::<PFN_vkAllocateMemory, Funzione>(crate::memoria::vkAllocateMemory) }),
    ("vkBeginCommandBuffer", unsafe { std::mem::transmute::<PFN_vkBeginCommandBuffer, Funzione>(crate::comandi::vkBeginCommandBuffer) }),
    ("vkBindBufferMemory", unsafe { std::mem::transmute::<PFN_vkBindBufferMemory, Funzione>(crate::memoria::vkBindBufferMemory) }),
    ("vkBindBufferMemory2", unsafe { std::mem::transmute::<PFN_vkBindBufferMemory2, Funzione>(crate::memoria::vkBindBufferMemory2) }),
    ("vkBindImageMemory", unsafe { std::mem::transmute::<PFN_vkBindImageMemory, Funzione>(crate::immagini::vkBindImageMemory) }),
    ("vkBindImageMemory2", unsafe { std::mem::transmute::<PFN_vkBindImageMemory2, Funzione>(crate::immagini::vkBindImageMemory2) }),
    ("vkCmdBeginConditionalRenderingEXT", unsafe { std::mem::transmute::<PFN_vkCmdBeginConditionalRenderingEXT, Funzione>(crate::comandi::vkCmdBeginConditionalRenderingEXT) }),
    ("vkCmdBeginQuery", unsafe { std::mem::transmute::<PFN_vkCmdBeginQuery, Funzione>(crate::comandi::vkCmdBeginQuery) }),
    ("vkCmdBeginQueryIndexedEXT", unsafe { std::mem::transmute::<PFN_vkCmdBeginQueryIndexedEXT, Funzione>(crate::comandi::vkCmdBeginQueryIndexedEXT) }),
    ("vkCmdBeginRenderPass", unsafe { std::mem::transmute::<PFN_vkCmdBeginRenderPass, Funzione>(crate::passate::vkCmdBeginRenderPass) }),
    ("vkCmdBeginRenderPass2", unsafe { std::mem::transmute::<PFN_vkCmdBeginRenderPass2, Funzione>(crate::passate::vkCmdBeginRenderPass2) }),
    ("vkCmdBeginRendering", unsafe { std::mem::transmute::<PFN_vkCmdBeginRendering, Funzione>(crate::passate::vkCmdBeginRendering) }),
    ("vkCmdBeginTransformFeedbackEXT", unsafe { std::mem::transmute::<PFN_vkCmdBeginTransformFeedbackEXT, Funzione>(crate::comandi::vkCmdBeginTransformFeedbackEXT) }),
    ("vkCmdBindDescriptorSets", unsafe { std::mem::transmute::<PFN_vkCmdBindDescriptorSets, Funzione>(crate::comandi::vkCmdBindDescriptorSets) }),
    ("vkCmdBindDescriptorSets2KHR", unsafe { std::mem::transmute::<PFN_vkCmdBindDescriptorSets2KHR, Funzione>(crate::comandi::vkCmdBindDescriptorSets2KHR) }),
    ("vkCmdBindIndexBuffer", unsafe { std::mem::transmute::<PFN_vkCmdBindIndexBuffer, Funzione>(crate::disegni::vkCmdBindIndexBuffer) }),
    ("vkCmdBindIndexBuffer2KHR", unsafe { std::mem::transmute::<PFN_vkCmdBindIndexBuffer2KHR, Funzione>(crate::disegni::vkCmdBindIndexBuffer2KHR) }),
    ("vkCmdBindPipeline", unsafe { std::mem::transmute::<PFN_vkCmdBindPipeline, Funzione>(crate::comandi::vkCmdBindPipeline) }),
    ("vkCmdBindTransformFeedbackBuffersEXT", unsafe { std::mem::transmute::<PFN_vkCmdBindTransformFeedbackBuffersEXT, Funzione>(crate::comandi::vkCmdBindTransformFeedbackBuffersEXT) }),
    ("vkCmdBindVertexBuffers", unsafe { std::mem::transmute::<PFN_vkCmdBindVertexBuffers, Funzione>(crate::disegni::vkCmdBindVertexBuffers) }),
    ("vkCmdBindVertexBuffers2", unsafe { std::mem::transmute::<PFN_vkCmdBindVertexBuffers2, Funzione>(crate::disegni::vkCmdBindVertexBuffers2) }),
    ("vkCmdBlitImage", unsafe { std::mem::transmute::<PFN_vkCmdBlitImage, Funzione>(crate::copie::vkCmdBlitImage) }),
    ("vkCmdBlitImage2", unsafe { std::mem::transmute::<PFN_vkCmdBlitImage2, Funzione>(crate::copie::vkCmdBlitImage2) }),
    ("vkCmdClearAttachments", unsafe { std::mem::transmute::<PFN_vkCmdClearAttachments, Funzione>(crate::passate::vkCmdClearAttachments) }),
    ("vkCmdClearColorImage", unsafe { std::mem::transmute::<PFN_vkCmdClearColorImage, Funzione>(crate::copie::vkCmdClearColorImage) }),
    ("vkCmdClearDepthStencilImage", unsafe { std::mem::transmute::<PFN_vkCmdClearDepthStencilImage, Funzione>(crate::copie::vkCmdClearDepthStencilImage) }),
    ("vkCmdCopyBuffer", unsafe { std::mem::transmute::<PFN_vkCmdCopyBuffer, Funzione>(crate::comandi::vkCmdCopyBuffer) }),
    ("vkCmdCopyBuffer2", unsafe { std::mem::transmute::<PFN_vkCmdCopyBuffer2, Funzione>(crate::comandi::vkCmdCopyBuffer2) }),
    ("vkCmdCopyBufferToImage", unsafe { std::mem::transmute::<PFN_vkCmdCopyBufferToImage, Funzione>(crate::copie::vkCmdCopyBufferToImage) }),
    ("vkCmdCopyBufferToImage2", unsafe { std::mem::transmute::<PFN_vkCmdCopyBufferToImage2, Funzione>(crate::copie::vkCmdCopyBufferToImage2) }),
    ("vkCmdCopyImage", unsafe { std::mem::transmute::<PFN_vkCmdCopyImage, Funzione>(crate::copie::vkCmdCopyImage) }),
    ("vkCmdCopyImage2", unsafe { std::mem::transmute::<PFN_vkCmdCopyImage2, Funzione>(crate::copie::vkCmdCopyImage2) }),
    ("vkCmdCopyImageToBuffer", unsafe { std::mem::transmute::<PFN_vkCmdCopyImageToBuffer, Funzione>(crate::copie::vkCmdCopyImageToBuffer) }),
    ("vkCmdCopyImageToBuffer2", unsafe { std::mem::transmute::<PFN_vkCmdCopyImageToBuffer2, Funzione>(crate::copie::vkCmdCopyImageToBuffer2) }),
    ("vkCmdCopyQueryPoolResults", unsafe { std::mem::transmute::<PFN_vkCmdCopyQueryPoolResults, Funzione>(crate::comandi::vkCmdCopyQueryPoolResults) }),
    ("vkCmdDispatch", unsafe { std::mem::transmute::<PFN_vkCmdDispatch, Funzione>(crate::comandi::vkCmdDispatch) }),
    ("vkCmdDispatchBase", unsafe { std::mem::transmute::<PFN_vkCmdDispatchBase, Funzione>(crate::comandi::vkCmdDispatchBase) }),
    ("vkCmdDispatchIndirect", unsafe { std::mem::transmute::<PFN_vkCmdDispatchIndirect, Funzione>(crate::comandi::vkCmdDispatchIndirect) }),
    ("vkCmdDraw", unsafe { std::mem::transmute::<PFN_vkCmdDraw, Funzione>(crate::disegni::vkCmdDraw) }),
    ("vkCmdDrawIndexed", unsafe { std::mem::transmute::<PFN_vkCmdDrawIndexed, Funzione>(crate::disegni::vkCmdDrawIndexed) }),
    ("vkCmdDrawIndexedIndirect", unsafe { std::mem::transmute::<PFN_vkCmdDrawIndexedIndirect, Funzione>(crate::disegni::vkCmdDrawIndexedIndirect) }),
    ("vkCmdDrawIndexedIndirectCount", unsafe { std::mem::transmute::<PFN_vkCmdDrawIndexedIndirectCount, Funzione>(crate::disegni::vkCmdDrawIndexedIndirectCount) }),
    ("vkCmdDrawIndirect", unsafe { std::mem::transmute::<PFN_vkCmdDrawIndirect, Funzione>(crate::disegni::vkCmdDrawIndirect) }),
    ("vkCmdDrawIndirectByteCountEXT", unsafe { std::mem::transmute::<PFN_vkCmdDrawIndirectByteCountEXT, Funzione>(crate::disegni::vkCmdDrawIndirectByteCountEXT) }),
    ("vkCmdDrawIndirectCount", unsafe { std::mem::transmute::<PFN_vkCmdDrawIndirectCount, Funzione>(crate::disegni::vkCmdDrawIndirectCount) }),
    ("vkCmdEndConditionalRenderingEXT", unsafe { std::mem::transmute::<PFN_vkCmdEndConditionalRenderingEXT, Funzione>(crate::comandi::vkCmdEndConditionalRenderingEXT) }),
    ("vkCmdEndQuery", unsafe { std::mem::transmute::<PFN_vkCmdEndQuery, Funzione>(crate::comandi::vkCmdEndQuery) }),
    ("vkCmdEndQueryIndexedEXT", unsafe { std::mem::transmute::<PFN_vkCmdEndQueryIndexedEXT, Funzione>(crate::comandi::vkCmdEndQueryIndexedEXT) }),
    ("vkCmdEndRenderPass", unsafe { std::mem::transmute::<PFN_vkCmdEndRenderPass, Funzione>(crate::passate::vkCmdEndRenderPass) }),
    ("vkCmdEndRenderPass2", unsafe { std::mem::transmute::<PFN_vkCmdEndRenderPass2, Funzione>(crate::passate::vkCmdEndRenderPass2) }),
    ("vkCmdEndRendering", unsafe { std::mem::transmute::<PFN_vkCmdEndRendering, Funzione>(crate::passate::vkCmdEndRendering) }),
    ("vkCmdEndTransformFeedbackEXT", unsafe { std::mem::transmute::<PFN_vkCmdEndTransformFeedbackEXT, Funzione>(crate::comandi::vkCmdEndTransformFeedbackEXT) }),
    ("vkCmdExecuteCommands", unsafe { std::mem::transmute::<PFN_vkCmdExecuteCommands, Funzione>(crate::comandi::vkCmdExecuteCommands) }),
    ("vkCmdFillBuffer", unsafe { std::mem::transmute::<PFN_vkCmdFillBuffer, Funzione>(crate::comandi::vkCmdFillBuffer) }),
    ("vkCmdNextSubpass", unsafe { std::mem::transmute::<PFN_vkCmdNextSubpass, Funzione>(crate::passate::vkCmdNextSubpass) }),
    ("vkCmdNextSubpass2", unsafe { std::mem::transmute::<PFN_vkCmdNextSubpass2, Funzione>(crate::passate::vkCmdNextSubpass2) }),
    ("vkCmdPipelineBarrier", unsafe { std::mem::transmute::<PFN_vkCmdPipelineBarrier, Funzione>(crate::comandi::vkCmdPipelineBarrier) }),
    ("vkCmdPipelineBarrier2", unsafe { std::mem::transmute::<PFN_vkCmdPipelineBarrier2, Funzione>(crate::comandi::vkCmdPipelineBarrier2) }),
    ("vkCmdPushConstants", unsafe { std::mem::transmute::<PFN_vkCmdPushConstants, Funzione>(crate::comandi::vkCmdPushConstants) }),
    ("vkCmdPushConstants2KHR", unsafe { std::mem::transmute::<PFN_vkCmdPushConstants2KHR, Funzione>(crate::comandi::vkCmdPushConstants2KHR) }),
    ("vkCmdPushDescriptorSet2KHR", unsafe { std::mem::transmute::<PFN_vkCmdPushDescriptorSet2KHR, Funzione>(crate::legami::vkCmdPushDescriptorSet2KHR) }),
    ("vkCmdPushDescriptorSetKHR", unsafe { std::mem::transmute::<PFN_vkCmdPushDescriptorSetKHR, Funzione>(crate::legami::vkCmdPushDescriptorSetKHR) }),
    ("vkCmdPushDescriptorSetWithTemplate2KHR", unsafe { std::mem::transmute::<PFN_vkCmdPushDescriptorSetWithTemplate2KHR, Funzione>(crate::legami::vkCmdPushDescriptorSetWithTemplate2KHR) }),
    ("vkCmdPushDescriptorSetWithTemplateKHR", unsafe { std::mem::transmute::<PFN_vkCmdPushDescriptorSetWithTemplateKHR, Funzione>(crate::legami::vkCmdPushDescriptorSetWithTemplateKHR) }),
    ("vkCmdResetEvent", unsafe { std::mem::transmute::<PFN_vkCmdResetEvent, Funzione>(crate::comandi::vkCmdResetEvent) }),
    ("vkCmdResetEvent2", unsafe { std::mem::transmute::<PFN_vkCmdResetEvent2, Funzione>(crate::comandi::vkCmdResetEvent2) }),
    ("vkCmdResetQueryPool", unsafe { std::mem::transmute::<PFN_vkCmdResetQueryPool, Funzione>(crate::comandi::vkCmdResetQueryPool) }),
    ("vkCmdResolveImage", unsafe { std::mem::transmute::<PFN_vkCmdResolveImage, Funzione>(crate::copie::vkCmdResolveImage) }),
    ("vkCmdResolveImage2", unsafe { std::mem::transmute::<PFN_vkCmdResolveImage2, Funzione>(crate::copie::vkCmdResolveImage2) }),
    ("vkCmdSetAlphaToCoverageEnableEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetAlphaToCoverageEnableEXT, Funzione>(crate::disegni::vkCmdSetAlphaToCoverageEnableEXT) }),
    ("vkCmdSetAlphaToOneEnableEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetAlphaToOneEnableEXT, Funzione>(crate::disegni::vkCmdSetAlphaToOneEnableEXT) }),
    ("vkCmdSetBlendConstants", unsafe { std::mem::transmute::<PFN_vkCmdSetBlendConstants, Funzione>(crate::disegni::vkCmdSetBlendConstants) }),
    ("vkCmdSetColorBlendEnableEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetColorBlendEnableEXT, Funzione>(crate::disegni::vkCmdSetColorBlendEnableEXT) }),
    ("vkCmdSetColorBlendEquationEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetColorBlendEquationEXT, Funzione>(crate::disegni::vkCmdSetColorBlendEquationEXT) }),
    ("vkCmdSetColorWriteMaskEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetColorWriteMaskEXT, Funzione>(crate::disegni::vkCmdSetColorWriteMaskEXT) }),
    ("vkCmdSetCullMode", unsafe { std::mem::transmute::<PFN_vkCmdSetCullMode, Funzione>(crate::disegni::vkCmdSetCullMode) }),
    ("vkCmdSetDepthBias", unsafe { std::mem::transmute::<PFN_vkCmdSetDepthBias, Funzione>(crate::disegni::vkCmdSetDepthBias) }),
    ("vkCmdSetDepthBiasEnable", unsafe { std::mem::transmute::<PFN_vkCmdSetDepthBiasEnable, Funzione>(crate::disegni::vkCmdSetDepthBiasEnable) }),
    ("vkCmdSetDepthBounds", unsafe { std::mem::transmute::<PFN_vkCmdSetDepthBounds, Funzione>(crate::disegni::vkCmdSetDepthBounds) }),
    ("vkCmdSetDepthBoundsTestEnable", unsafe { std::mem::transmute::<PFN_vkCmdSetDepthBoundsTestEnable, Funzione>(crate::disegni::vkCmdSetDepthBoundsTestEnable) }),
    ("vkCmdSetDepthClampEnableEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetDepthClampEnableEXT, Funzione>(crate::disegni::vkCmdSetDepthClampEnableEXT) }),
    ("vkCmdSetDepthClipEnableEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetDepthClipEnableEXT, Funzione>(crate::disegni::vkCmdSetDepthClipEnableEXT) }),
    ("vkCmdSetDepthClipNegativeOneToOneEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetDepthClipNegativeOneToOneEXT, Funzione>(crate::disegni::vkCmdSetDepthClipNegativeOneToOneEXT) }),
    ("vkCmdSetDepthCompareOp", unsafe { std::mem::transmute::<PFN_vkCmdSetDepthCompareOp, Funzione>(crate::disegni::vkCmdSetDepthCompareOp) }),
    ("vkCmdSetDepthTestEnable", unsafe { std::mem::transmute::<PFN_vkCmdSetDepthTestEnable, Funzione>(crate::disegni::vkCmdSetDepthTestEnable) }),
    ("vkCmdSetDepthWriteEnable", unsafe { std::mem::transmute::<PFN_vkCmdSetDepthWriteEnable, Funzione>(crate::disegni::vkCmdSetDepthWriteEnable) }),
    ("vkCmdSetEvent", unsafe { std::mem::transmute::<PFN_vkCmdSetEvent, Funzione>(crate::comandi::vkCmdSetEvent) }),
    ("vkCmdSetEvent2", unsafe { std::mem::transmute::<PFN_vkCmdSetEvent2, Funzione>(crate::comandi::vkCmdSetEvent2) }),
    ("vkCmdSetFrontFace", unsafe { std::mem::transmute::<PFN_vkCmdSetFrontFace, Funzione>(crate::disegni::vkCmdSetFrontFace) }),
    ("vkCmdSetLineRasterizationModeEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetLineRasterizationModeEXT, Funzione>(crate::disegni::vkCmdSetLineRasterizationModeEXT) }),
    ("vkCmdSetLineStippleEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetLineStippleEXT, Funzione>(crate::disegni::vkCmdSetLineStippleEXT) }),
    ("vkCmdSetLineStippleEnableEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetLineStippleEnableEXT, Funzione>(crate::disegni::vkCmdSetLineStippleEnableEXT) }),
    ("vkCmdSetLineWidth", unsafe { std::mem::transmute::<PFN_vkCmdSetLineWidth, Funzione>(crate::disegni::vkCmdSetLineWidth) }),
    ("vkCmdSetLogicOpEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetLogicOpEXT, Funzione>(crate::disegni::vkCmdSetLogicOpEXT) }),
    ("vkCmdSetLogicOpEnableEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetLogicOpEnableEXT, Funzione>(crate::disegni::vkCmdSetLogicOpEnableEXT) }),
    ("vkCmdSetPolygonModeEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetPolygonModeEXT, Funzione>(crate::disegni::vkCmdSetPolygonModeEXT) }),
    ("vkCmdSetPrimitiveRestartEnable", unsafe { std::mem::transmute::<PFN_vkCmdSetPrimitiveRestartEnable, Funzione>(crate::disegni::vkCmdSetPrimitiveRestartEnable) }),
    ("vkCmdSetPrimitiveTopology", unsafe { std::mem::transmute::<PFN_vkCmdSetPrimitiveTopology, Funzione>(crate::disegni::vkCmdSetPrimitiveTopology) }),
    ("vkCmdSetProvokingVertexModeEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetProvokingVertexModeEXT, Funzione>(crate::disegni::vkCmdSetProvokingVertexModeEXT) }),
    ("vkCmdSetRasterizationSamplesEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetRasterizationSamplesEXT, Funzione>(crate::disegni::vkCmdSetRasterizationSamplesEXT) }),
    ("vkCmdSetRasterizerDiscardEnable", unsafe { std::mem::transmute::<PFN_vkCmdSetRasterizerDiscardEnable, Funzione>(crate::disegni::vkCmdSetRasterizerDiscardEnable) }),
    ("vkCmdSetSampleMaskEXT", unsafe { std::mem::transmute::<PFN_vkCmdSetSampleMaskEXT, Funzione>(crate::disegni::vkCmdSetSampleMaskEXT) }),
    ("vkCmdSetScissor", unsafe { std::mem::transmute::<PFN_vkCmdSetScissor, Funzione>(crate::disegni::vkCmdSetScissor) }),
    ("vkCmdSetScissorWithCount", unsafe { std::mem::transmute::<PFN_vkCmdSetScissorWithCount, Funzione>(crate::disegni::vkCmdSetScissorWithCount) }),
    ("vkCmdSetStencilCompareMask", unsafe { std::mem::transmute::<PFN_vkCmdSetStencilCompareMask, Funzione>(crate::disegni::vkCmdSetStencilCompareMask) }),
    ("vkCmdSetStencilOp", unsafe { std::mem::transmute::<PFN_vkCmdSetStencilOp, Funzione>(crate::disegni::vkCmdSetStencilOp) }),
    ("vkCmdSetStencilReference", unsafe { std::mem::transmute::<PFN_vkCmdSetStencilReference, Funzione>(crate::disegni::vkCmdSetStencilReference) }),
    ("vkCmdSetStencilTestEnable", unsafe { std::mem::transmute::<PFN_vkCmdSetStencilTestEnable, Funzione>(crate::disegni::vkCmdSetStencilTestEnable) }),
    ("vkCmdSetStencilWriteMask", unsafe { std::mem::transmute::<PFN_vkCmdSetStencilWriteMask, Funzione>(crate::disegni::vkCmdSetStencilWriteMask) }),
    ("vkCmdSetViewport", unsafe { std::mem::transmute::<PFN_vkCmdSetViewport, Funzione>(crate::disegni::vkCmdSetViewport) }),
    ("vkCmdSetViewportWithCount", unsafe { std::mem::transmute::<PFN_vkCmdSetViewportWithCount, Funzione>(crate::disegni::vkCmdSetViewportWithCount) }),
    ("vkCmdUpdateBuffer", unsafe { std::mem::transmute::<PFN_vkCmdUpdateBuffer, Funzione>(crate::comandi::vkCmdUpdateBuffer) }),
    ("vkCmdWaitEvents", unsafe { std::mem::transmute::<PFN_vkCmdWaitEvents, Funzione>(crate::comandi::vkCmdWaitEvents) }),
    ("vkCmdWaitEvents2", unsafe { std::mem::transmute::<PFN_vkCmdWaitEvents2, Funzione>(crate::comandi::vkCmdWaitEvents2) }),
    ("vkCmdWriteTimestamp", unsafe { std::mem::transmute::<PFN_vkCmdWriteTimestamp, Funzione>(crate::comandi::vkCmdWriteTimestamp) }),
    ("vkCmdWriteTimestamp2", unsafe { std::mem::transmute::<PFN_vkCmdWriteTimestamp2, Funzione>(crate::comandi::vkCmdWriteTimestamp2) }),
    ("vkCreateBuffer", unsafe { std::mem::transmute::<PFN_vkCreateBuffer, Funzione>(crate::memoria::vkCreateBuffer) }),
    ("vkCreateBufferView", unsafe { std::mem::transmute::<PFN_vkCreateBufferView, Funzione>(crate::immagini::vkCreateBufferView) }),
    ("vkCreateCommandPool", unsafe { std::mem::transmute::<PFN_vkCreateCommandPool, Funzione>(crate::comandi::vkCreateCommandPool) }),
    ("vkCreateComputePipelines", unsafe { std::mem::transmute::<PFN_vkCreateComputePipelines, Funzione>(crate::programmi::vkCreateComputePipelines) }),
    ("vkCreateDescriptorPool", unsafe { std::mem::transmute::<PFN_vkCreateDescriptorPool, Funzione>(crate::legami::vkCreateDescriptorPool) }),
    ("vkCreateDescriptorSetLayout", unsafe { std::mem::transmute::<PFN_vkCreateDescriptorSetLayout, Funzione>(crate::legami::vkCreateDescriptorSetLayout) }),
    ("vkCreateDescriptorUpdateTemplate", unsafe { std::mem::transmute::<PFN_vkCreateDescriptorUpdateTemplate, Funzione>(crate::legami::vkCreateDescriptorUpdateTemplate) }),
    ("vkCreateDevice", unsafe { std::mem::transmute::<PFN_vkCreateDevice, Funzione>(crate::istanza::vkCreateDevice) }),
    ("vkCreateEvent", unsafe { std::mem::transmute::<PFN_vkCreateEvent, Funzione>(crate::coda::vkCreateEvent) }),
    ("vkCreateFence", unsafe { std::mem::transmute::<PFN_vkCreateFence, Funzione>(crate::coda::vkCreateFence) }),
    ("vkCreateFramebuffer", unsafe { std::mem::transmute::<PFN_vkCreateFramebuffer, Funzione>(crate::passate::vkCreateFramebuffer) }),
    ("vkCreateGraphicsPipelines", unsafe { std::mem::transmute::<PFN_vkCreateGraphicsPipelines, Funzione>(crate::disegni::vkCreateGraphicsPipelines) }),
    ("vkCreateImage", unsafe { std::mem::transmute::<PFN_vkCreateImage, Funzione>(crate::immagini::vkCreateImage) }),
    ("vkCreateImageView", unsafe { std::mem::transmute::<PFN_vkCreateImageView, Funzione>(crate::immagini::vkCreateImageView) }),
    ("vkCreateInstance", unsafe { std::mem::transmute::<PFN_vkCreateInstance, Funzione>(crate::istanza::vkCreateInstance) }),
    ("vkCreatePipelineCache", unsafe { std::mem::transmute::<PFN_vkCreatePipelineCache, Funzione>(crate::programmi::vkCreatePipelineCache) }),
    ("vkCreatePipelineLayout", unsafe { std::mem::transmute::<PFN_vkCreatePipelineLayout, Funzione>(crate::legami::vkCreatePipelineLayout) }),
    ("vkCreatePrivateDataSlot", unsafe { std::mem::transmute::<PFN_vkCreatePrivateDataSlot, Funzione>(crate::istanza::vkCreatePrivateDataSlot) }),
    ("vkCreateQueryPool", unsafe { std::mem::transmute::<PFN_vkCreateQueryPool, Funzione>(crate::coda::vkCreateQueryPool) }),
    ("vkCreateRenderPass", unsafe { std::mem::transmute::<PFN_vkCreateRenderPass, Funzione>(crate::passate::vkCreateRenderPass) }),
    ("vkCreateRenderPass2", unsafe { std::mem::transmute::<PFN_vkCreateRenderPass2, Funzione>(crate::passate::vkCreateRenderPass2) }),
    ("vkCreateSampler", unsafe { std::mem::transmute::<PFN_vkCreateSampler, Funzione>(crate::immagini::vkCreateSampler) }),
    ("vkCreateSemaphore", unsafe { std::mem::transmute::<PFN_vkCreateSemaphore, Funzione>(crate::coda::vkCreateSemaphore) }),
    ("vkCreateShaderModule", unsafe { std::mem::transmute::<PFN_vkCreateShaderModule, Funzione>(crate::programmi::vkCreateShaderModule) }),
    ("vkCreateSwapchainKHR", unsafe { std::mem::transmute::<PFN_vkCreateSwapchainKHR, Funzione>(crate::schermo::vkCreateSwapchainKHR) }),
    ("vkDestroyBuffer", unsafe { std::mem::transmute::<PFN_vkDestroyBuffer, Funzione>(crate::memoria::vkDestroyBuffer) }),
    ("vkDestroyBufferView", unsafe { std::mem::transmute::<PFN_vkDestroyBufferView, Funzione>(crate::immagini::vkDestroyBufferView) }),
    ("vkDestroyCommandPool", unsafe { std::mem::transmute::<PFN_vkDestroyCommandPool, Funzione>(crate::comandi::vkDestroyCommandPool) }),
    ("vkDestroyDescriptorPool", unsafe { std::mem::transmute::<PFN_vkDestroyDescriptorPool, Funzione>(crate::legami::vkDestroyDescriptorPool) }),
    ("vkDestroyDescriptorSetLayout", unsafe { std::mem::transmute::<PFN_vkDestroyDescriptorSetLayout, Funzione>(crate::legami::vkDestroyDescriptorSetLayout) }),
    ("vkDestroyDescriptorUpdateTemplate", unsafe { std::mem::transmute::<PFN_vkDestroyDescriptorUpdateTemplate, Funzione>(crate::legami::vkDestroyDescriptorUpdateTemplate) }),
    ("vkDestroyDevice", unsafe { std::mem::transmute::<PFN_vkDestroyDevice, Funzione>(crate::istanza::vkDestroyDevice) }),
    ("vkDestroyEvent", unsafe { std::mem::transmute::<PFN_vkDestroyEvent, Funzione>(crate::coda::vkDestroyEvent) }),
    ("vkDestroyFence", unsafe { std::mem::transmute::<PFN_vkDestroyFence, Funzione>(crate::coda::vkDestroyFence) }),
    ("vkDestroyFramebuffer", unsafe { std::mem::transmute::<PFN_vkDestroyFramebuffer, Funzione>(crate::passate::vkDestroyFramebuffer) }),
    ("vkDestroyImage", unsafe { std::mem::transmute::<PFN_vkDestroyImage, Funzione>(crate::immagini::vkDestroyImage) }),
    ("vkDestroyImageView", unsafe { std::mem::transmute::<PFN_vkDestroyImageView, Funzione>(crate::immagini::vkDestroyImageView) }),
    ("vkDestroyInstance", unsafe { std::mem::transmute::<PFN_vkDestroyInstance, Funzione>(crate::istanza::vkDestroyInstance) }),
    ("vkDestroyPipeline", unsafe { std::mem::transmute::<PFN_vkDestroyPipeline, Funzione>(crate::programmi::vkDestroyPipeline) }),
    ("vkDestroyPipelineCache", unsafe { std::mem::transmute::<PFN_vkDestroyPipelineCache, Funzione>(crate::programmi::vkDestroyPipelineCache) }),
    ("vkDestroyPipelineLayout", unsafe { std::mem::transmute::<PFN_vkDestroyPipelineLayout, Funzione>(crate::legami::vkDestroyPipelineLayout) }),
    ("vkDestroyPrivateDataSlot", unsafe { std::mem::transmute::<PFN_vkDestroyPrivateDataSlot, Funzione>(crate::istanza::vkDestroyPrivateDataSlot) }),
    ("vkDestroyQueryPool", unsafe { std::mem::transmute::<PFN_vkDestroyQueryPool, Funzione>(crate::coda::vkDestroyQueryPool) }),
    ("vkDestroyRenderPass", unsafe { std::mem::transmute::<PFN_vkDestroyRenderPass, Funzione>(crate::passate::vkDestroyRenderPass) }),
    ("vkDestroySampler", unsafe { std::mem::transmute::<PFN_vkDestroySampler, Funzione>(crate::immagini::vkDestroySampler) }),
    ("vkDestroySemaphore", unsafe { std::mem::transmute::<PFN_vkDestroySemaphore, Funzione>(crate::coda::vkDestroySemaphore) }),
    ("vkDestroyShaderModule", unsafe { std::mem::transmute::<PFN_vkDestroyShaderModule, Funzione>(crate::programmi::vkDestroyShaderModule) }),
    ("vkDestroySwapchainKHR", unsafe { std::mem::transmute::<PFN_vkDestroySwapchainKHR, Funzione>(crate::schermo::vkDestroySwapchainKHR) }),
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
    ("vkGetCalibratedTimestampsKHR", unsafe { std::mem::transmute::<PFN_vkGetCalibratedTimestampsKHR, Funzione>(crate::coda::vkGetCalibratedTimestampsKHR) }),
    ("vkGetDescriptorSetLayoutSupport", unsafe { std::mem::transmute::<PFN_vkGetDescriptorSetLayoutSupport, Funzione>(crate::legami::vkGetDescriptorSetLayoutSupport) }),
    ("vkGetDeviceBufferMemoryRequirements", unsafe { std::mem::transmute::<PFN_vkGetDeviceBufferMemoryRequirements, Funzione>(crate::memoria::vkGetDeviceBufferMemoryRequirements) }),
    ("vkGetDeviceGroupPeerMemoryFeatures", unsafe { std::mem::transmute::<PFN_vkGetDeviceGroupPeerMemoryFeatures, Funzione>(crate::istanza::vkGetDeviceGroupPeerMemoryFeatures) }),
    ("vkGetDeviceGroupPresentCapabilitiesKHR", unsafe { std::mem::transmute::<PFN_vkGetDeviceGroupPresentCapabilitiesKHR, Funzione>(crate::schermo::vkGetDeviceGroupPresentCapabilitiesKHR) }),
    ("vkGetDeviceGroupSurfacePresentModesKHR", unsafe { std::mem::transmute::<PFN_vkGetDeviceGroupSurfacePresentModesKHR, Funzione>(crate::schermo::vkGetDeviceGroupSurfacePresentModesKHR) }),
    ("vkGetDeviceImageMemoryRequirements", unsafe { std::mem::transmute::<PFN_vkGetDeviceImageMemoryRequirements, Funzione>(crate::immagini::vkGetDeviceImageMemoryRequirements) }),
    ("vkGetDeviceImageSparseMemoryRequirements", unsafe { std::mem::transmute::<PFN_vkGetDeviceImageSparseMemoryRequirements, Funzione>(crate::immagini::vkGetDeviceImageSparseMemoryRequirements) }),
    ("vkGetDeviceImageSubresourceLayoutKHR", unsafe { std::mem::transmute::<PFN_vkGetDeviceImageSubresourceLayoutKHR, Funzione>(crate::immagini::vkGetDeviceImageSubresourceLayoutKHR) }),
    ("vkGetDeviceMemoryCommitment", unsafe { std::mem::transmute::<PFN_vkGetDeviceMemoryCommitment, Funzione>(crate::memoria::vkGetDeviceMemoryCommitment) }),
    ("vkGetDeviceMemoryOpaqueCaptureAddress", unsafe { std::mem::transmute::<PFN_vkGetDeviceMemoryOpaqueCaptureAddress, Funzione>(crate::memoria::vkGetDeviceMemoryOpaqueCaptureAddress) }),
    ("vkGetDeviceProcAddr", unsafe { std::mem::transmute::<PFN_vkGetDeviceProcAddr, Funzione>(crate::vkGetDeviceProcAddr) }),
    ("vkGetDeviceQueue", unsafe { std::mem::transmute::<PFN_vkGetDeviceQueue, Funzione>(crate::istanza::vkGetDeviceQueue) }),
    ("vkGetDeviceQueue2", unsafe { std::mem::transmute::<PFN_vkGetDeviceQueue2, Funzione>(crate::istanza::vkGetDeviceQueue2) }),
    ("vkGetEventStatus", unsafe { std::mem::transmute::<PFN_vkGetEventStatus, Funzione>(crate::coda::vkGetEventStatus) }),
    ("vkGetFenceStatus", unsafe { std::mem::transmute::<PFN_vkGetFenceStatus, Funzione>(crate::coda::vkGetFenceStatus) }),
    ("vkGetImageMemoryRequirements", unsafe { std::mem::transmute::<PFN_vkGetImageMemoryRequirements, Funzione>(crate::immagini::vkGetImageMemoryRequirements) }),
    ("vkGetImageMemoryRequirements2", unsafe { std::mem::transmute::<PFN_vkGetImageMemoryRequirements2, Funzione>(crate::immagini::vkGetImageMemoryRequirements2) }),
    ("vkGetImageSparseMemoryRequirements", unsafe { std::mem::transmute::<PFN_vkGetImageSparseMemoryRequirements, Funzione>(crate::immagini::vkGetImageSparseMemoryRequirements) }),
    ("vkGetImageSparseMemoryRequirements2", unsafe { std::mem::transmute::<PFN_vkGetImageSparseMemoryRequirements2, Funzione>(crate::immagini::vkGetImageSparseMemoryRequirements2) }),
    ("vkGetImageSubresourceLayout", unsafe { std::mem::transmute::<PFN_vkGetImageSubresourceLayout, Funzione>(crate::immagini::vkGetImageSubresourceLayout) }),
    ("vkGetImageSubresourceLayout2KHR", unsafe { std::mem::transmute::<PFN_vkGetImageSubresourceLayout2KHR, Funzione>(crate::immagini::vkGetImageSubresourceLayout2KHR) }),
    ("vkGetInstanceProcAddr", unsafe { std::mem::transmute::<PFN_vkGetInstanceProcAddr, Funzione>(crate::vkGetInstanceProcAddr) }),
    ("vkGetPhysicalDeviceCalibrateableTimeDomainsKHR", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceCalibrateableTimeDomainsKHR, Funzione>(crate::coda::vkGetPhysicalDeviceCalibrateableTimeDomainsKHR) }),
    ("vkGetPhysicalDeviceExternalBufferProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceExternalBufferProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceExternalBufferProperties) }),
    ("vkGetPhysicalDeviceExternalFenceProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceExternalFenceProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceExternalFenceProperties) }),
    ("vkGetPhysicalDeviceExternalSemaphoreProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceExternalSemaphoreProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceExternalSemaphoreProperties) }),
    ("vkGetPhysicalDeviceFeatures", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceFeatures, Funzione>(crate::istanza::vkGetPhysicalDeviceFeatures) }),
    ("vkGetPhysicalDeviceFeatures2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceFeatures2, Funzione>(crate::istanza::vkGetPhysicalDeviceFeatures2) }),
    ("vkGetPhysicalDeviceFormatProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceFormatProperties, Funzione>(crate::immagini::vkGetPhysicalDeviceFormatProperties) }),
    ("vkGetPhysicalDeviceFormatProperties2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceFormatProperties2, Funzione>(crate::immagini::vkGetPhysicalDeviceFormatProperties2) }),
    ("vkGetPhysicalDeviceImageFormatProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceImageFormatProperties, Funzione>(crate::immagini::vkGetPhysicalDeviceImageFormatProperties) }),
    ("vkGetPhysicalDeviceImageFormatProperties2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceImageFormatProperties2, Funzione>(crate::immagini::vkGetPhysicalDeviceImageFormatProperties2) }),
    ("vkGetPhysicalDeviceMemoryProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceMemoryProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceMemoryProperties) }),
    ("vkGetPhysicalDeviceMemoryProperties2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceMemoryProperties2, Funzione>(crate::istanza::vkGetPhysicalDeviceMemoryProperties2) }),
    ("vkGetPhysicalDevicePresentRectanglesKHR", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDevicePresentRectanglesKHR, Funzione>(crate::schermo::vkGetPhysicalDevicePresentRectanglesKHR) }),
    ("vkGetPhysicalDeviceProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceProperties) }),
    ("vkGetPhysicalDeviceProperties2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceProperties2, Funzione>(crate::istanza::vkGetPhysicalDeviceProperties2) }),
    ("vkGetPhysicalDeviceQueueFamilyProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceQueueFamilyProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceQueueFamilyProperties) }),
    ("vkGetPhysicalDeviceQueueFamilyProperties2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceQueueFamilyProperties2, Funzione>(crate::istanza::vkGetPhysicalDeviceQueueFamilyProperties2) }),
    ("vkGetPhysicalDeviceSparseImageFormatProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceSparseImageFormatProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceSparseImageFormatProperties) }),
    ("vkGetPhysicalDeviceSparseImageFormatProperties2", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceSparseImageFormatProperties2, Funzione>(crate::istanza::vkGetPhysicalDeviceSparseImageFormatProperties2) }),
    ("vkGetPhysicalDeviceSurfaceCapabilities2KHR", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceSurfaceCapabilities2KHR, Funzione>(crate::schermo::vkGetPhysicalDeviceSurfaceCapabilities2KHR) }),
    ("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceSurfaceCapabilitiesKHR, Funzione>(crate::schermo::vkGetPhysicalDeviceSurfaceCapabilitiesKHR) }),
    ("vkGetPhysicalDeviceSurfaceFormats2KHR", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceSurfaceFormats2KHR, Funzione>(crate::schermo::vkGetPhysicalDeviceSurfaceFormats2KHR) }),
    ("vkGetPhysicalDeviceSurfaceFormatsKHR", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceSurfaceFormatsKHR, Funzione>(crate::schermo::vkGetPhysicalDeviceSurfaceFormatsKHR) }),
    ("vkGetPhysicalDeviceSurfacePresentModesKHR", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceSurfacePresentModesKHR, Funzione>(crate::schermo::vkGetPhysicalDeviceSurfacePresentModesKHR) }),
    ("vkGetPhysicalDeviceSurfaceSupportKHR", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceSurfaceSupportKHR, Funzione>(crate::schermo::vkGetPhysicalDeviceSurfaceSupportKHR) }),
    ("vkGetPhysicalDeviceToolProperties", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceToolProperties, Funzione>(crate::istanza::vkGetPhysicalDeviceToolProperties) }),
    ("vkGetPhysicalDeviceWaylandPresentationSupportKHR", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceWaylandPresentationSupportKHR, Funzione>(crate::schermo::vkGetPhysicalDeviceWaylandPresentationSupportKHR) }),
    ("vkGetPhysicalDeviceXcbPresentationSupportKHR", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceXcbPresentationSupportKHR, Funzione>(crate::schermo::vkGetPhysicalDeviceXcbPresentationSupportKHR) }),
    ("vkGetPhysicalDeviceXlibPresentationSupportKHR", unsafe { std::mem::transmute::<PFN_vkGetPhysicalDeviceXlibPresentationSupportKHR, Funzione>(crate::schermo::vkGetPhysicalDeviceXlibPresentationSupportKHR) }),
    ("vkGetPipelineCacheData", unsafe { std::mem::transmute::<PFN_vkGetPipelineCacheData, Funzione>(crate::programmi::vkGetPipelineCacheData) }),
    ("vkGetPrivateData", unsafe { std::mem::transmute::<PFN_vkGetPrivateData, Funzione>(crate::istanza::vkGetPrivateData) }),
    ("vkGetQueryPoolResults", unsafe { std::mem::transmute::<PFN_vkGetQueryPoolResults, Funzione>(crate::coda::vkGetQueryPoolResults) }),
    ("vkGetRenderAreaGranularity", unsafe { std::mem::transmute::<PFN_vkGetRenderAreaGranularity, Funzione>(crate::passate::vkGetRenderAreaGranularity) }),
    ("vkGetRenderingAreaGranularityKHR", unsafe { std::mem::transmute::<PFN_vkGetRenderingAreaGranularityKHR, Funzione>(crate::passate::vkGetRenderingAreaGranularityKHR) }),
    ("vkGetSemaphoreCounterValue", unsafe { std::mem::transmute::<PFN_vkGetSemaphoreCounterValue, Funzione>(crate::coda::vkGetSemaphoreCounterValue) }),
    ("vkGetSwapchainImagesKHR", unsafe { std::mem::transmute::<PFN_vkGetSwapchainImagesKHR, Funzione>(crate::schermo::vkGetSwapchainImagesKHR) }),
    ("vkInvalidateMappedMemoryRanges", unsafe { std::mem::transmute::<PFN_vkInvalidateMappedMemoryRanges, Funzione>(crate::memoria::vkInvalidateMappedMemoryRanges) }),
    ("vkMapMemory", unsafe { std::mem::transmute::<PFN_vkMapMemory, Funzione>(crate::memoria::vkMapMemory) }),
    ("vkMapMemory2KHR", unsafe { std::mem::transmute::<PFN_vkMapMemory2KHR, Funzione>(crate::memoria::vkMapMemory2KHR) }),
    ("vkMergePipelineCaches", unsafe { std::mem::transmute::<PFN_vkMergePipelineCaches, Funzione>(crate::programmi::vkMergePipelineCaches) }),
    ("vkQueueBindSparse", unsafe { std::mem::transmute::<PFN_vkQueueBindSparse, Funzione>(crate::coda::vkQueueBindSparse) }),
    ("vkQueuePresentKHR", unsafe { std::mem::transmute::<PFN_vkQueuePresentKHR, Funzione>(crate::schermo::vkQueuePresentKHR) }),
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
    ("vkSetPrivateData", unsafe { std::mem::transmute::<PFN_vkSetPrivateData, Funzione>(crate::istanza::vkSetPrivateData) }),
    ("vkSignalSemaphore", unsafe { std::mem::transmute::<PFN_vkSignalSemaphore, Funzione>(crate::coda::vkSignalSemaphore) }),
    ("vkTrimCommandPool", unsafe { std::mem::transmute::<PFN_vkTrimCommandPool, Funzione>(crate::comandi::vkTrimCommandPool) }),
    ("vkUnmapMemory", unsafe { std::mem::transmute::<PFN_vkUnmapMemory, Funzione>(crate::memoria::vkUnmapMemory) }),
    ("vkUnmapMemory2KHR", unsafe { std::mem::transmute::<PFN_vkUnmapMemory2KHR, Funzione>(crate::memoria::vkUnmapMemory2KHR) }),
    ("vkUpdateDescriptorSetWithTemplate", unsafe { std::mem::transmute::<PFN_vkUpdateDescriptorSetWithTemplate, Funzione>(crate::legami::vkUpdateDescriptorSetWithTemplate) }),
    ("vkUpdateDescriptorSets", unsafe { std::mem::transmute::<PFN_vkUpdateDescriptorSets, Funzione>(crate::legami::vkUpdateDescriptorSets) }),
    ("vkWaitForFences", unsafe { std::mem::transmute::<PFN_vkWaitForFences, Funzione>(crate::coda::vkWaitForFences) }),
    ("vkWaitSemaphores", unsafe { std::mem::transmute::<PFN_vkWaitSemaphores, Funzione>(crate::coda::vkWaitSemaphores) }),
];
pub static FORMATI: &[(VkFormat, u8, [(u8, u8); 4], &str)] = &[
    (1, 1, [(4, 4), (0, 4), (0, 0), (0, 0)], "UNORM"),
    (2, 2, [(12, 4), (8, 4), (4, 4), (0, 4)], "UNORM"),
    (3, 2, [(4, 4), (8, 4), (12, 4), (0, 4)], "UNORM"),
    (4, 2, [(11, 5), (5, 6), (0, 5), (0, 0)], "UNORM"),
    (5, 2, [(0, 5), (5, 6), (11, 5), (0, 0)], "UNORM"),
    (6, 2, [(11, 5), (6, 5), (1, 5), (0, 1)], "UNORM"),
    (7, 2, [(1, 5), (6, 5), (11, 5), (0, 1)], "UNORM"),
    (8, 2, [(10, 5), (5, 5), (0, 5), (15, 1)], "UNORM"),
    (1000470000, 2, [(0, 5), (5, 5), (10, 5), (15, 1)], "UNORM"),
    (1000470001, 1, [(0, 0), (0, 0), (0, 0), (0, 8)], "UNORM"),
    (9, 1, [(0, 8), (0, 0), (0, 0), (0, 0)], "UNORM"),
    (10, 1, [(0, 8), (0, 0), (0, 0), (0, 0)], "SNORM"),
    (11, 1, [(0, 8), (0, 0), (0, 0), (0, 0)], "USCALED"),
    (12, 1, [(0, 8), (0, 0), (0, 0), (0, 0)], "SSCALED"),
    (13, 1, [(0, 8), (0, 0), (0, 0), (0, 0)], "UINT"),
    (14, 1, [(0, 8), (0, 0), (0, 0), (0, 0)], "SINT"),
    (15, 1, [(0, 8), (0, 0), (0, 0), (0, 0)], "SRGB"),
    (16, 2, [(0, 8), (8, 8), (0, 0), (0, 0)], "UNORM"),
    (17, 2, [(0, 8), (8, 8), (0, 0), (0, 0)], "SNORM"),
    (18, 2, [(0, 8), (8, 8), (0, 0), (0, 0)], "USCALED"),
    (19, 2, [(0, 8), (8, 8), (0, 0), (0, 0)], "SSCALED"),
    (20, 2, [(0, 8), (8, 8), (0, 0), (0, 0)], "UINT"),
    (21, 2, [(0, 8), (8, 8), (0, 0), (0, 0)], "SINT"),
    (22, 2, [(0, 8), (8, 8), (0, 0), (0, 0)], "SRGB"),
    (23, 3, [(0, 8), (8, 8), (16, 8), (0, 0)], "UNORM"),
    (24, 3, [(0, 8), (8, 8), (16, 8), (0, 0)], "SNORM"),
    (25, 3, [(0, 8), (8, 8), (16, 8), (0, 0)], "USCALED"),
    (26, 3, [(0, 8), (8, 8), (16, 8), (0, 0)], "SSCALED"),
    (27, 3, [(0, 8), (8, 8), (16, 8), (0, 0)], "UINT"),
    (28, 3, [(0, 8), (8, 8), (16, 8), (0, 0)], "SINT"),
    (29, 3, [(0, 8), (8, 8), (16, 8), (0, 0)], "SRGB"),
    (30, 3, [(16, 8), (8, 8), (0, 8), (0, 0)], "UNORM"),
    (31, 3, [(16, 8), (8, 8), (0, 8), (0, 0)], "SNORM"),
    (32, 3, [(16, 8), (8, 8), (0, 8), (0, 0)], "USCALED"),
    (33, 3, [(16, 8), (8, 8), (0, 8), (0, 0)], "SSCALED"),
    (34, 3, [(16, 8), (8, 8), (0, 8), (0, 0)], "UINT"),
    (35, 3, [(16, 8), (8, 8), (0, 8), (0, 0)], "SINT"),
    (36, 3, [(16, 8), (8, 8), (0, 8), (0, 0)], "SRGB"),
    (37, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "UNORM"),
    (38, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "SNORM"),
    (39, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "USCALED"),
    (40, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "SSCALED"),
    (41, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "UINT"),
    (42, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "SINT"),
    (43, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "SRGB"),
    (44, 4, [(16, 8), (8, 8), (0, 8), (24, 8)], "UNORM"),
    (45, 4, [(16, 8), (8, 8), (0, 8), (24, 8)], "SNORM"),
    (46, 4, [(16, 8), (8, 8), (0, 8), (24, 8)], "USCALED"),
    (47, 4, [(16, 8), (8, 8), (0, 8), (24, 8)], "SSCALED"),
    (48, 4, [(16, 8), (8, 8), (0, 8), (24, 8)], "UINT"),
    (49, 4, [(16, 8), (8, 8), (0, 8), (24, 8)], "SINT"),
    (50, 4, [(16, 8), (8, 8), (0, 8), (24, 8)], "SRGB"),
    (51, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "UNORM"),
    (52, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "SNORM"),
    (53, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "USCALED"),
    (54, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "SSCALED"),
    (55, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "UINT"),
    (56, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "SINT"),
    (57, 4, [(0, 8), (8, 8), (16, 8), (24, 8)], "SRGB"),
    (58, 4, [(20, 10), (10, 10), (0, 10), (30, 2)], "UNORM"),
    (59, 4, [(20, 10), (10, 10), (0, 10), (30, 2)], "SNORM"),
    (60, 4, [(20, 10), (10, 10), (0, 10), (30, 2)], "USCALED"),
    (61, 4, [(20, 10), (10, 10), (0, 10), (30, 2)], "SSCALED"),
    (62, 4, [(20, 10), (10, 10), (0, 10), (30, 2)], "UINT"),
    (63, 4, [(20, 10), (10, 10), (0, 10), (30, 2)], "SINT"),
    (64, 4, [(0, 10), (10, 10), (20, 10), (30, 2)], "UNORM"),
    (65, 4, [(0, 10), (10, 10), (20, 10), (30, 2)], "SNORM"),
    (66, 4, [(0, 10), (10, 10), (20, 10), (30, 2)], "USCALED"),
    (67, 4, [(0, 10), (10, 10), (20, 10), (30, 2)], "SSCALED"),
    (68, 4, [(0, 10), (10, 10), (20, 10), (30, 2)], "UINT"),
    (69, 4, [(0, 10), (10, 10), (20, 10), (30, 2)], "SINT"),
    (70, 2, [(0, 16), (0, 0), (0, 0), (0, 0)], "UNORM"),
    (71, 2, [(0, 16), (0, 0), (0, 0), (0, 0)], "SNORM"),
    (72, 2, [(0, 16), (0, 0), (0, 0), (0, 0)], "USCALED"),
    (73, 2, [(0, 16), (0, 0), (0, 0), (0, 0)], "SSCALED"),
    (74, 2, [(0, 16), (0, 0), (0, 0), (0, 0)], "UINT"),
    (75, 2, [(0, 16), (0, 0), (0, 0), (0, 0)], "SINT"),
    (76, 2, [(0, 16), (0, 0), (0, 0), (0, 0)], "SFLOAT"),
    (77, 4, [(0, 16), (16, 16), (0, 0), (0, 0)], "UNORM"),
    (78, 4, [(0, 16), (16, 16), (0, 0), (0, 0)], "SNORM"),
    (79, 4, [(0, 16), (16, 16), (0, 0), (0, 0)], "USCALED"),
    (80, 4, [(0, 16), (16, 16), (0, 0), (0, 0)], "SSCALED"),
    (81, 4, [(0, 16), (16, 16), (0, 0), (0, 0)], "UINT"),
    (82, 4, [(0, 16), (16, 16), (0, 0), (0, 0)], "SINT"),
    (83, 4, [(0, 16), (16, 16), (0, 0), (0, 0)], "SFLOAT"),
    (84, 6, [(0, 16), (16, 16), (32, 16), (0, 0)], "UNORM"),
    (85, 6, [(0, 16), (16, 16), (32, 16), (0, 0)], "SNORM"),
    (86, 6, [(0, 16), (16, 16), (32, 16), (0, 0)], "USCALED"),
    (87, 6, [(0, 16), (16, 16), (32, 16), (0, 0)], "SSCALED"),
    (88, 6, [(0, 16), (16, 16), (32, 16), (0, 0)], "UINT"),
    (89, 6, [(0, 16), (16, 16), (32, 16), (0, 0)], "SINT"),
    (90, 6, [(0, 16), (16, 16), (32, 16), (0, 0)], "SFLOAT"),
    (91, 8, [(0, 16), (16, 16), (32, 16), (48, 16)], "UNORM"),
    (92, 8, [(0, 16), (16, 16), (32, 16), (48, 16)], "SNORM"),
    (93, 8, [(0, 16), (16, 16), (32, 16), (48, 16)], "USCALED"),
    (94, 8, [(0, 16), (16, 16), (32, 16), (48, 16)], "SSCALED"),
    (95, 8, [(0, 16), (16, 16), (32, 16), (48, 16)], "UINT"),
    (96, 8, [(0, 16), (16, 16), (32, 16), (48, 16)], "SINT"),
    (97, 8, [(0, 16), (16, 16), (32, 16), (48, 16)], "SFLOAT"),
    (98, 4, [(0, 32), (0, 0), (0, 0), (0, 0)], "UINT"),
    (99, 4, [(0, 32), (0, 0), (0, 0), (0, 0)], "SINT"),
    (100, 4, [(0, 32), (0, 0), (0, 0), (0, 0)], "SFLOAT"),
    (101, 8, [(0, 32), (32, 32), (0, 0), (0, 0)], "UINT"),
    (102, 8, [(0, 32), (32, 32), (0, 0), (0, 0)], "SINT"),
    (103, 8, [(0, 32), (32, 32), (0, 0), (0, 0)], "SFLOAT"),
    (104, 12, [(0, 32), (32, 32), (64, 32), (0, 0)], "UINT"),
    (105, 12, [(0, 32), (32, 32), (64, 32), (0, 0)], "SINT"),
    (106, 12, [(0, 32), (32, 32), (64, 32), (0, 0)], "SFLOAT"),
    (107, 16, [(0, 32), (32, 32), (64, 32), (96, 32)], "UINT"),
    (108, 16, [(0, 32), (32, 32), (64, 32), (96, 32)], "SINT"),
    (109, 16, [(0, 32), (32, 32), (64, 32), (96, 32)], "SFLOAT"),
    (110, 8, [(0, 64), (0, 0), (0, 0), (0, 0)], "UINT"),
    (111, 8, [(0, 64), (0, 0), (0, 0), (0, 0)], "SINT"),
    (112, 8, [(0, 64), (0, 0), (0, 0), (0, 0)], "SFLOAT"),
    (113, 16, [(0, 64), (64, 64), (0, 0), (0, 0)], "UINT"),
    (114, 16, [(0, 64), (64, 64), (0, 0), (0, 0)], "SINT"),
    (115, 16, [(0, 64), (64, 64), (0, 0), (0, 0)], "SFLOAT"),
    (122, 4, [(0, 11), (11, 11), (22, 10), (0, 0)], "UFLOAT"),
    (123, 4, [(0, 9), (9, 9), (18, 9), (0, 0)], "EFLOAT"),
    (124, 2, [(0, 16), (0, 0), (0, 0), (0, 0)], "UNORM"),
    (125, 4, [(0, 24), (0, 0), (0, 0), (0, 0)], "UNORM"),
    (126, 4, [(0, 32), (0, 0), (0, 0), (0, 0)], "SFLOAT"),
    (1000340000, 2, [(8, 4), (4, 4), (0, 4), (12, 4)], "UNORM"),
    (1000340001, 2, [(0, 4), (4, 4), (8, 4), (12, 4)], "UNORM"),
];

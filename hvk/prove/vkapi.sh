#!/bin/bash
# La libreria Vulkan nostra e quella di Mesa devono rispondere le stesse cose a vkapi.c. Con «valgrind» controlla anche la memoria.
set -e
cd "$(dirname "$0")"; D=/tmp/vkapi; mkdir -p $D
(cd ../icd && python3 vk.py >/dev/null && cargo build --release 2>&1 | grep -E '^error' -A7 || true)
cc -O1 -Wall -o $D/vkapi vkapi.c -lvulkan
cat >$D/tutto.comp <<'G'
#version 450
#extension GL_EXT_nonuniform_qualifier : require
#define N(i) nonuniformEXT(i)
layout(local_size_x = 4) in;
layout(constant_id = 7) const uint PIU = 1; layout(constant_id = 9) const float PER = 2;
layout(set = 0, binding = 0) buffer Esce { uint v[]; } esce;
layout(set = 0, binding = 2) buffer Mobili { uint v[]; } mobili[3];
layout(set = 0, binding = 4) uniform Ferme { uvec4 v[4]; } ferme[2];
layout(set = 1, binding = 0) uniform Una { uvec4 v[4]; } una;
layout(set = 1, binding = 1) readonly buffer Due { uint v[]; } due[2];
layout(push_constant) uniform P { uint a, giro; uvec2 b; vec4 c; } p;
void main() {
	uint i = gl_GlobalInvocationID.x + 12 * gl_GlobalInvocationID.y, k = i % 3;
	uint r = mobili[N(k)].v[i] + ferme[N(i & 1)].v[i % 4][k] * 3 + una.v[i % 4].x + due[N(i & 1)].v[i] + due[1].v.length();
	esce.v[p.giro * 24 + i] = r + PIU + uint(PER * 8) + p.a + p.b.y + floatBitsToUint(p.c[i & 3]) + mobili[2].v.length() + gl_NumWorkGroups.x;
}
G
cat >$D/conta.comp <<'G'
#version 450
layout(local_size_x = 64) in;
layout(set = 0, binding = 0) buffer Esce { uint v[]; } esce;
void main() {
	if (gl_NumWorkGroups.x == 1) { if (gl_LocalInvocationIndex == 0) { esce.v[1024] = 7; esce.v[1025] = 3; esce.v[1026] = 2; } }
	else { atomicAdd(esce.v[1027], 1); atomicMax(esce.v[1028], gl_GlobalInvocationID.x + 1000 * gl_GlobalInvocationID.y); }
}
G
for f in tutto conta; do glslangValidator -V --target-env vulkan1.1 -o $D/$f.spv $D/$f.comp >/dev/null; done
echo "{\"file_format_version\": \"1.0.1\", \"ICD\": {\"library_path\": \"$PWD/../icd/target/release/libvulkan_haiku.so\", \"api_version\": \"1.3.0\"}}" >$D/noi.json
cd $D
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json timeout 100 ./vkapi >mesa.txt || true
HVK_DIRE=1 VK_DRIVER_FILES=$D/noi.json timeout 100 ${1:-} ./vkapi >noi.txt || true
diff mesa.txt noi.txt && echo "Uguali: $(wc -l <noi.txt) righe"

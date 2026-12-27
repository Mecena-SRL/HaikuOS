// Prova la libreria Vulkan funzione per funzione: ciò che stampa deve essere uguale su ogni Vulkan. Si lancia da vkapi.sh.
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <vulkan/vulkan.h>
#define V(x) do { VkResult r_ = (x); if (r_) { printf("riga %d, %s: %d\n", __LINE__, #x, r_); exit(3); } } while (0)
#define T(t) .sType = VK_STRUCTURE_TYPE_##t
#define CMD VK_PIPELINE_STAGE_ALL_COMMANDS_BIT
static VkPhysicalDevice pd; static VkDevice d; static VkQueue q; static VkCommandPool cp; static VkDescriptorPool dp; static uint32_t tipo;
typedef struct { VkBuffer b; VkDeviceMemory m; uint32_t *p; } B;

static B crea(size_t n) {
	B b; VkMemoryRequirements r;
	V(vkCreateBuffer(d, &(VkBufferCreateInfo){T(BUFFER_CREATE_INFO), .size = n, .usage = 0x1ff & ~12}, 0, &b.b));
	vkGetBufferMemoryRequirements(d, b.b, &r);
	V(vkAllocateMemory(d, &(VkMemoryAllocateInfo){T(MEMORY_ALLOCATE_INFO), .allocationSize = r.size + 256, .memoryTypeIndex = tipo}, 0, &b.m));
	V(vkBindBufferMemory(d, b.b, b.m, 256));
	V(vkMapMemory(d, b.m, 256, VK_WHOLE_SIZE, 0, (void **)&b.p));
	memset(b.p, 0, n);
	return b;
}
static void via(B b) { vkDestroyBuffer(d, b.b, 0); vkUnmapMemory(d, b.m); vkFreeMemory(d, b.m, 0); }
static VkCommandBuffer apri(VkCommandBufferLevel l, VkCommandBufferUsageFlags u) {
	VkCommandBuffer c;
	V(vkAllocateCommandBuffers(d, &(VkCommandBufferAllocateInfo){T(COMMAND_BUFFER_ALLOCATE_INFO), .commandPool = cp, .level = l, .commandBufferCount = 1}, &c));
	V(vkBeginCommandBuffer(c, &(VkCommandBufferBeginInfo){T(COMMAND_BUFFER_BEGIN_INFO), .flags = u, .pInheritanceInfo = &(VkCommandBufferInheritanceInfo){T(COMMAND_BUFFER_INHERITANCE_INFO)}}));
	return c;
}
static void manda(VkCommandBuffer c, VkFence f) { V(vkQueueSubmit(q, 1, &(VkSubmitInfo){T(SUBMIT_INFO), .commandBufferCount = 1, .pCommandBuffers = &c}, f)); }
static void fai(VkCommandBuffer c) { V(vkEndCommandBuffer(c)); manda(c, 0); V(vkQueueWaitIdle(q)); vkFreeCommandBuffers(d, cp, 1, &c); }
static void ferma(VkCommandBuffer c) { vkCmdPipelineBarrier(c, CMD, CMD, 0, 1, &(VkMemoryBarrier){T(MEMORY_BARRIER), .srcAccessMask = VK_ACCESS_MEMORY_WRITE_BIT, .dstAccessMask = VK_ACCESS_MEMORY_READ_BIT | VK_ACCESS_MEMORY_WRITE_BIT}, 0, 0, 0, 0); }
static void di(const char *che, uint32_t *p, int n) { printf("%s:", che); for (int i = 0; i < n; i++) printf(" %x", p[i]); puts(""); }
static VkPipeline programma(const char *f, VkPipelineLayout l, const VkSpecializationInfo *s, VkPipelineCache pc) {
	static uint32_t t[1 << 16]; FILE *h = fopen(f, "rb"); if (!h) { perror(f); exit(2); } size_t n = fread(t, 1, sizeof t, h); fclose(h);
	VkShaderModule m; VkPipeline p;
	V(vkCreateShaderModule(d, &(VkShaderModuleCreateInfo){T(SHADER_MODULE_CREATE_INFO), .codeSize = n, .pCode = t}, 0, &m));
	V(vkCreateComputePipelines(d, pc, 1, &(VkComputePipelineCreateInfo){T(COMPUTE_PIPELINE_CREATE_INFO), .stage = {T(PIPELINE_SHADER_STAGE_CREATE_INFO), .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = m, .pName = "main", .pSpecializationInfo = s}, .layout = l, .basePipelineIndex = -1}, 0, &p));
	vkDestroyShaderModule(d, m, 0);
	return p;
}
static VkSemaphore linea;
static VkEvent ev;
static void *altro_filo(void *x) {
	usleep(30000); V(vkSetEvent(d, ev));
	V(vkSignalSemaphore(d, &(VkSemaphoreSignalInfo){T(SEMAPHORE_SIGNAL_INFO), .semaphore = linea, .value = 5}));
	return x;
}

int main(void) {
	VkInstance in; uint32_t n = 1;
	V(vkCreateInstance(&(VkInstanceCreateInfo){T(INSTANCE_CREATE_INFO), .pApplicationInfo = &(VkApplicationInfo){T(APPLICATION_INFO), .apiVersion = VK_API_VERSION_1_2}}, 0, &in));
	VkResult r = vkEnumeratePhysicalDevices(in, &n, &pd); if (r < 0 || !n) return 4;
	VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd, &mp);
	while ((mp.memoryTypes[tipo].propertyFlags & 6) != 6) tipo++;
	VkPhysicalDeviceTimelineSemaphoreFeatures ts = {T(PHYSICAL_DEVICE_TIMELINE_SEMAPHORE_FEATURES)};
	VkPhysicalDeviceHostQueryResetFeatures hq = {T(PHYSICAL_DEVICE_HOST_QUERY_RESET_FEATURES), .pNext = &ts};
	VkPhysicalDeviceFeatures2 f2 = {T(PHYSICAL_DEVICE_FEATURES_2), .pNext = &hq}; vkGetPhysicalDeviceFeatures2(pd, &f2);
	printf("linee di tempo %d, azzerare dal processore %d, robusta %d\n", ts.timelineSemaphore, hq.hostQueryReset, f2.features.robustBufferAccess);
	const char *ext[] = {"VK_KHR_timeline_semaphore", "VK_EXT_host_query_reset"}; float uno = 1;
	V(vkCreateDevice(pd, &(VkDeviceCreateInfo){T(DEVICE_CREATE_INFO), .pNext = &f2, .queueCreateInfoCount = 1, .pQueueCreateInfos = &(VkDeviceQueueCreateInfo){T(DEVICE_QUEUE_CREATE_INFO), .queueCount = 1, .pQueuePriorities = &uno}, .enabledExtensionCount = 2, .ppEnabledExtensionNames = ext}, 0, &d));
	vkGetDeviceQueue(d, 0, 0, &q);
	V(vkCreateCommandPool(d, &(VkCommandPoolCreateInfo){T(COMMAND_POOL_CREATE_INFO), .flags = 2}, 0, &cp));

	// Copie: a parole e a byte, riempimenti, aggiornamenti.
	B a = crea(4096), b = crea(4096), c = crea(65536);
	for (int i = 0; i < 1024; i++) a.p[i] = i * 0x01030507u;
	VkCommandBuffer k = apri(0, 0);
	vkCmdFillBuffer(k, b.b, 64, VK_WHOLE_SIZE, 0xabcd1234); ferma(k);
	vkCmdCopyBuffer(k, a.b, b.b, 3, (VkBufferCopy[]){{4, 0, 16}, {3, 33, 7}, {1021, 2047, 1030}});
	vkCmdUpdateBuffer(k, b.b, 20, 8, a.p + 9);
	fai(k);
	di("copie", b.p, 20); di("a byte", b.p + 510, 6); di("in fondo", b.p + 766, 5); di("ultima", b.p + 1023, 1);

	// Descrittori: due gruppi, file, spostamenti mobili, copie, modelli di aggiornamento.
	VkShaderStageFlags tutte = VK_SHADER_STAGE_COMPUTE_BIT; VkDescriptorSetLayout sl[2]; VkPipelineLayout pl;
	VkDescriptorType BUF = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, MOB = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER_DYNAMIC, UNI = VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER, UMO = VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC;
	V(vkCreateDescriptorSetLayout(d, &(VkDescriptorSetLayoutCreateInfo){T(DESCRIPTOR_SET_LAYOUT_CREATE_INFO), .bindingCount = 3, .pBindings = (VkDescriptorSetLayoutBinding[]){{4, UNI, 2, tutte}, {0, BUF, 1, tutte}, {2, MOB, 3, tutte}}}, 0, sl));
	V(vkCreateDescriptorSetLayout(d, &(VkDescriptorSetLayoutCreateInfo){T(DESCRIPTOR_SET_LAYOUT_CREATE_INFO), .bindingCount = 2, .pBindings = (VkDescriptorSetLayoutBinding[]){{0, UMO, 1, tutte}, {1, BUF, 2, tutte}}}, 0, sl + 1));
	V(vkCreatePipelineLayout(d, &(VkPipelineLayoutCreateInfo){T(PIPELINE_LAYOUT_CREATE_INFO), .setLayoutCount = 2, .pSetLayouts = sl, .pushConstantRangeCount = 1, .pPushConstantRanges = &(VkPushConstantRange){tutte, 0, 32}}, 0, &pl));
	V(vkCreateDescriptorPool(d, &(VkDescriptorPoolCreateInfo){T(DESCRIPTOR_POOL_CREATE_INFO), .flags = 1, .maxSets = 8, .poolSizeCount = 4, .pPoolSizes = (VkDescriptorPoolSize[]){{BUF, 24}, {MOB, 24}, {UNI, 16}, {UMO, 8}}}, 0, &dp));
	VkDescriptorSet s[4];
	V(vkAllocateDescriptorSets(d, &(VkDescriptorSetAllocateInfo){T(DESCRIPTOR_SET_ALLOCATE_INFO), .descriptorPool = dp, .descriptorSetCount = 4, .pSetLayouts = (VkDescriptorSetLayout[]){sl[0], sl[1], sl[0], sl[1]}}, s));
	VkDescriptorBufferInfo bi[] = {{c.b, 0, 32768}, {a.b, 0, 256}, {a.b, 256, 256}, {a.b, 512, 256}, {a.b, 1024, 64}, {a.b, 1280, 64}, {a.b, 1536, 64}, {b.b, 0, 256}, {b.b, 2048, VK_WHOLE_SIZE}};
	vkUpdateDescriptorSets(d, 4, (VkWriteDescriptorSet[]){
		{T(WRITE_DESCRIPTOR_SET), .dstSet = s[0], .dstBinding = 0, .descriptorCount = 1, .descriptorType = BUF, .pBufferInfo = bi},
		{T(WRITE_DESCRIPTOR_SET), .dstSet = s[0], .dstBinding = 2, .descriptorCount = 3, .descriptorType = MOB, .pBufferInfo = bi + 1},
		{T(WRITE_DESCRIPTOR_SET), .dstSet = s[0], .dstBinding = 4, .descriptorCount = 2, .descriptorType = UNI, .pBufferInfo = bi + 4},
		{T(WRITE_DESCRIPTOR_SET), .dstSet = s[1], .dstBinding = 0, .descriptorCount = 1, .descriptorType = UMO, .pBufferInfo = bi + 6}}, 0, 0);
	VkDescriptorUpdateTemplate mo;
	V(vkCreateDescriptorUpdateTemplate(d, &(VkDescriptorUpdateTemplateCreateInfo){T(DESCRIPTOR_UPDATE_TEMPLATE_CREATE_INFO), .descriptorUpdateEntryCount = 1, .pDescriptorUpdateEntries = &(VkDescriptorUpdateTemplateEntry){1, 0, 2, BUF, 0, sizeof *bi}, .descriptorSetLayout = sl[1]}, 0, &mo));
	vkUpdateDescriptorSetWithTemplate(d, s[1], mo, bi + 7); vkDestroyDescriptorUpdateTemplate(d, mo, 0);
	vkUpdateDescriptorSets(d, 0, 0, 5, (VkCopyDescriptorSet[]){
		{T(COPY_DESCRIPTOR_SET), .srcSet = s[0], .srcBinding = 0, .dstSet = s[2], .dstBinding = 0, .descriptorCount = 1},
		{T(COPY_DESCRIPTOR_SET), .srcSet = s[0], .srcBinding = 2, .srcArrayElement = 1, .dstSet = s[2], .dstBinding = 2, .descriptorCount = 2},
		{T(COPY_DESCRIPTOR_SET), .srcSet = s[0], .srcBinding = 2, .dstSet = s[2], .dstBinding = 2, .dstArrayElement = 2, .descriptorCount = 1},
		{T(COPY_DESCRIPTOR_SET), .srcSet = s[0], .srcBinding = 4, .dstSet = s[2], .dstBinding = 4, .descriptorCount = 2},
		{T(COPY_DESCRIPTOR_SET), .srcSet = s[1], .srcBinding = 0, .dstSet = s[3], .dstBinding = 0, .descriptorCount = 3}}); // Prosegue nel legame dopo.
	VkPipelineCache pc; V(vkCreatePipelineCache(d, &(VkPipelineCacheCreateInfo){T(PIPELINE_CACHE_CREATE_INFO)}, 0, &pc));
	VkPipeline uno_ = programma("tutto.spv", pl, 0, pc), due = programma("tutto.spv", pl, &(VkSpecializationInfo){2, (VkSpecializationMapEntry[]){{7, 0, 4}, {9, 4, 4}}, 8, (uint32_t[]){5, 0x3f000000}}, pc);
	size_t quanto = 0; V(vkGetPipelineCacheData(d, pc, &quanto, 0)); printf("memoria dei programmi: %s\n", quanto >= 32 ? "ha una testa" : "vuota"); vkDestroyPipelineCache(d, pc, 0);
	k = apri(0, 0);
	uint32_t costanti[8] = {1, 2, 3, 4, 5, 6, 7, 8};
	vkCmdFillBuffer(k, c.b, 0, VK_WHOLE_SIZE, 0); ferma(k);
	for (int g = 0; g < 4; g++) {
		vkCmdBindPipeline(k, VK_PIPELINE_BIND_POINT_COMPUTE, g & 1 ? due : uno_);
		vkCmdBindDescriptorSets(k, VK_PIPELINE_BIND_POINT_COMPUTE, pl, 0, 2, s + (g & 2), 4, (uint32_t[]){256 * g, 512, 0, 256});
		costanti[1] = g; vkCmdPushConstants(k, pl, tutte, 0, 16, costanti); vkCmdPushConstants(k, pl, tutte, 16, 16, costanti + g);
		if (g == 3) vkCmdDispatchBase(k, 0, 0, 0, 3, 2, 1); else vkCmdDispatch(k, 3, 2, 1);
		ferma(k);
	}
	fai(k);
	for (int g = 0; g < 4; g++) di("descrittori", c.p + 24 * g, 24);

	// Un lancio che decide quanto è grande il prossimo; i secondari; la stessa lista mandata due volte.
	VkCommandBuffer sec = apri(1, VK_COMMAND_BUFFER_USAGE_SIMULTANEOUS_USE_BIT);
	VkPipeline conta = programma("conta.spv", pl, 0, 0);
	vkCmdBindPipeline(sec, VK_PIPELINE_BIND_POINT_COMPUTE, conta); vkCmdBindDescriptorSets(sec, VK_PIPELINE_BIND_POINT_COMPUTE, pl, 0, 2, s, 4, (uint32_t[4]){0});
	vkCmdDispatch(sec, 1, 1, 1); ferma(sec); vkCmdDispatchIndirect(sec, c.b, 1024 * 4); ferma(sec);
	V(vkEndCommandBuffer(sec));
	k = apri(0, VK_COMMAND_BUFFER_USAGE_SIMULTANEOUS_USE_BIT); vkCmdExecuteCommands(k, 2, (VkCommandBuffer[]){sec, sec}); V(vkEndCommandBuffer(k));
	VkFence fe; V(vkCreateFence(d, &(VkFenceCreateInfo){T(FENCE_CREATE_INFO), .flags = 1}, 0, &fe));
	printf("recinto già aperto %d", vkGetFenceStatus(d, fe)); V(vkResetFences(d, 1, &fe)); printf(", chiuso %d, scaduto %d\n", vkGetFenceStatus(d, fe), vkWaitForFences(d, 1, &fe, 1, 1000));
	manda(k, 0); manda(k, fe); V(vkWaitForFences(d, 1, &fe, 1, ~0ull));
	di("contati", c.p + 1024, 5);

	// Eventi e linee del tempo, mossi da un altro filo.
	V(vkCreateEvent(d, &(VkEventCreateInfo){T(EVENT_CREATE_INFO)}, 0, &ev));
	V(vkCreateSemaphore(d, &(VkSemaphoreCreateInfo){T(SEMAPHORE_CREATE_INFO), .pNext = &(VkSemaphoreTypeCreateInfo){T(SEMAPHORE_TYPE_CREATE_INFO), .semaphoreType = VK_SEMAPHORE_TYPE_TIMELINE, .initialValue = 3}}, 0, &linea));
	VkCommandBuffer x = apri(0, 0), y = apri(0, 0);
	vkCmdWaitEvents(x, 1, &ev, VK_PIPELINE_STAGE_HOST_BIT, CMD, 0, 0, 0, 0, 0, 0); vkCmdFillBuffer(x, b.b, 0, 8, 77); vkCmdResetEvent(x, ev, CMD); V(vkEndCommandBuffer(x));
	vkCmdCopyBuffer(y, b.b, b.b, 1, &(VkBufferCopy){0, 8, 8}); V(vkEndCommandBuffer(y));
	uint64_t v, w[] = {5}, z[] = {8}; VkPipelineStageFlags sta = CMD;
	V(vkGetSemaphoreCounterValue(d, linea, &v)); printf("evento %d, linea %d, ", vkGetEventStatus(d, ev), (int)v);
	pthread_t t; pthread_create(&t, 0, altro_filo, 0);
	manda(x, 0);
	V(vkQueueSubmit(q, 1, &(VkSubmitInfo){T(SUBMIT_INFO), .pNext = &(VkTimelineSemaphoreSubmitInfo){T(TIMELINE_SEMAPHORE_SUBMIT_INFO), .waitSemaphoreValueCount = 1, .pWaitSemaphoreValues = w, .signalSemaphoreValueCount = 1, .pSignalSemaphoreValues = z}, .waitSemaphoreCount = 1, .pWaitSemaphores = &linea, .pWaitDstStageMask = &sta, .commandBufferCount = 1, .pCommandBuffers = &y, .signalSemaphoreCount = 1, .pSignalSemaphores = &linea}, 0));
	V(vkWaitSemaphores(d, &(VkSemaphoreWaitInfo){T(SEMAPHORE_WAIT_INFO), .semaphoreCount = 1, .pSemaphores = &linea, .pValues = z}, ~0ull));
	pthread_join(t, 0); V(vkGetSemaphoreCounterValue(d, linea, &v)); printf("poi evento %d, linea %d\n", vkGetEventStatus(d, ev), (int)v);
	di("dopo l'attesa", b.p, 4);

	// Orologi.
	VkQueryPool qp; V(vkCreateQueryPool(d, &(VkQueryPoolCreateInfo){T(QUERY_POOL_CREATE_INFO), .queryType = VK_QUERY_TYPE_TIMESTAMP, .queryCount = 4}, 0, &qp));
	vkResetQueryPool(d, qp, 0, 4);
	uint64_t o[8] = {0}; printf("orologi non pronti %d", vkGetQueryPoolResults(d, qp, 0, 3, sizeof o, o, 16, 1 | 4));
	k = apri(0, 0); vkCmdWriteTimestamp(k, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, qp, 0); vkCmdBindPipeline(k, VK_PIPELINE_BIND_POINT_COMPUTE, uno_);
	vkCmdBindDescriptorSets(k, VK_PIPELINE_BIND_POINT_COMPUTE, pl, 0, 2, s, 4, (uint32_t[4]){0}); vkCmdPushConstants(k, pl, tutte, 0, 32, costanti); vkCmdDispatch(k, 3, 2, 1);
	vkCmdWriteTimestamp(k, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT, qp, 1); ferma(k); vkCmdCopyQueryPoolResults(k, qp, 0, 2, b.b, 0, 16, 1 | 2 | 4); fai(k);
	V(vkGetQueryPoolResults(d, qp, 0, 2, sizeof o, o, 16, 1 | 2)); uint64_t *g = (void *)b.p;
	printf(", in ordine %d, copiati %d, il terzo %d\n", o[0] && o[0] <= o[2], g[0] == o[0] && g[1] && g[2] == o[2] && g[3], vkGetQueryPoolResults(d, qp, 2, 1, 8, o, 8, 1));

	vkDestroyQueryPool(d, qp, 0); vkDestroyEvent(d, ev, 0); vkDestroySemaphore(d, linea, 0); vkDestroyFence(d, fe, 0);
	vkDestroyPipeline(d, uno_, 0); vkDestroyPipeline(d, due, 0); vkDestroyPipeline(d, conta, 0);
	V(vkFreeDescriptorSets(d, dp, 2, s)); V(vkResetDescriptorPool(d, dp, 0)); vkDestroyDescriptorPool(d, dp, 0);
	vkDestroyPipelineLayout(d, pl, 0); vkDestroyDescriptorSetLayout(d, sl[0], 0); vkDestroyDescriptorSetLayout(d, sl[1], 0);
	via(a); via(b); via(c); vkDestroyCommandPool(d, cp, 0); vkDestroyDevice(d, 0); vkDestroyInstance(in, 0);
	puts("fine");
}

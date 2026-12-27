// Fa girare programmi di calcolo SPIR-V sul Vulkan del sistema. Righe: prog.spv in.bin out.bin gx gy gz parole_out
#include <vulkan/vulkan.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#define V(x) do { VkResult r_ = (x); if (r_) { fprintf(stderr, "%s: %d\n", #x, r_); exit(3); } } while (0)
static VkDevice d; static VkPhysicalDevice pd; static uint32_t mt;
static void *leggi(const char *n, size_t *l) { FILE *f = fopen(n, "rb"); if (!f) { perror(n); exit(2);} fseek(f,0,SEEK_END); *l = ftell(f); rewind(f); void *p = malloc(*l+4); if (fread(p,1,*l,f)!=*l) exit(2); fclose(f); return p; }
typedef struct { VkBuffer b; VkDeviceMemory m; void *p; size_t n; } B;
static B crea(size_t n, VkBufferUsageFlags u) { B b = {.n=n}; VkBufferCreateInfo c={VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO,.size=n,.usage=u}; V(vkCreateBuffer(d,&c,0,&b.b)); VkMemoryRequirements r; vkGetBufferMemoryRequirements(d,b.b,&r); VkMemoryAllocateInfo a={VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO,.allocationSize=r.size,.memoryTypeIndex=mt}; V(vkAllocateMemory(d,&a,0,&b.m)); V(vkBindBufferMemory(d,b.b,b.m,0)); V(vkMapMemory(d,b.m,0,VK_WHOLE_SIZE,0,&b.p)); return b; }
static void via(B b) { vkDestroyBuffer(d,b.b,0); vkFreeMemory(d,b.m,0); }
int main(void) {
  VkInstance in; VkApplicationInfo ai={VK_STRUCTURE_TYPE_APPLICATION_INFO,.apiVersion=VK_API_VERSION_1_3}; VkInstanceCreateInfo ic={VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO,.pApplicationInfo=&ai}; V(vkCreateInstance(&ic,0,&in));
  uint32_t n=1; vkEnumeratePhysicalDevices(in,&n,&pd); if(!n) return 4;
  VkPhysicalDeviceMemoryProperties mp; vkGetPhysicalDeviceMemoryProperties(pd,&mp); for(mt=0;mt<mp.memoryTypeCount;mt++) if((mp.memoryTypes[mt].propertyFlags&6)==6) break;
  float pr=1; VkDeviceQueueCreateInfo q={VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO,.queueCount=1,.pQueuePriorities=&pr}; VkPhysicalDeviceFeatures ft; vkGetPhysicalDeviceFeatures(pd,&ft);
  VkDeviceCreateInfo dc={VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO,.queueCreateInfoCount=1,.pQueueCreateInfos=&q,.pEnabledFeatures=&ft}; V(vkCreateDevice(pd,&dc,0,&d)); VkQueue qu; vkGetDeviceQueue(d,0,0,&qu);
  VkDescriptorSetLayoutBinding bb[3]; for(int i=0;i<3;i++) bb[i]=(VkDescriptorSetLayoutBinding){i,i<2?VK_DESCRIPTOR_TYPE_STORAGE_BUFFER:VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER,1,VK_SHADER_STAGE_COMPUTE_BIT,0};
  VkDescriptorSetLayoutCreateInfo lc={VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,.bindingCount=3,.pBindings=bb}; VkDescriptorSetLayout sl; V(vkCreateDescriptorSetLayout(d,&lc,0,&sl));
  VkPushConstantRange pc={VK_SHADER_STAGE_COMPUTE_BIT,0,64}; VkPipelineLayoutCreateInfo pl={VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO,.setLayoutCount=1,.pSetLayouts=&sl,.pushConstantRangeCount=1,.pPushConstantRanges=&pc}; VkPipelineLayout la; V(vkCreatePipelineLayout(d,&pl,0,&la));
  VkDescriptorPoolSize ps[2]={{VK_DESCRIPTOR_TYPE_STORAGE_BUFFER,2},{VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER,1}}; VkDescriptorPoolCreateInfo pi={VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO,.maxSets=1,.poolSizeCount=2,.pPoolSizes=ps}; VkDescriptorPool po; V(vkCreateDescriptorPool(d,&pi,0,&po));
  VkDescriptorSetAllocateInfo sa={VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO,.descriptorPool=po,.descriptorSetCount=1,.pSetLayouts=&sl}; VkDescriptorSet se; V(vkAllocateDescriptorSets(d,&sa,&se));
  VkCommandPoolCreateInfo cp={VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO,.flags=VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT}; VkCommandPool co; V(vkCreateCommandPool(d,&cp,0,&co)); VkCommandBufferAllocateInfo ca={VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,.commandPool=co,.commandBufferCount=1}; VkCommandBuffer cb; V(vkAllocateCommandBuffers(d,&ca,&cb));
  char a[512],b[512],c[512]; unsigned x,y,z,po_; 
  while (scanf("%511s %511s %511s %u %u %u %u",a,b,c,&x,&y,&z,&po_)==7) {
    size_t ls,li; void *s=leggi(a,&ls); char *i=leggi(b,&li);
    B o=crea(po_*4,VK_BUFFER_USAGE_STORAGE_BUFFER_BIT), e=crea(li,VK_BUFFER_USAGE_STORAGE_BUFFER_BIT), u=crea(256,VK_BUFFER_USAGE_UNIFORM_BUFFER_BIT); memset(o.p,0,o.n); memcpy(e.p,i,li); memcpy(u.p,i,li<256?li:256);
    VkDescriptorBufferInfo bi[3]={{o.b,0,o.n},{e.b,0,e.n},{u.b,0,256}}; VkWriteDescriptorSet w[3]; for(int k=0;k<3;k++) w[k]=(VkWriteDescriptorSet){VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET,.dstSet=se,.dstBinding=k,.descriptorCount=1,.descriptorType=bb[k].descriptorType,.pBufferInfo=&bi[k]}; vkUpdateDescriptorSets(d,3,w,0,0);
    VkShaderModuleCreateInfo mc={VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO,.codeSize=ls,.pCode=s}; VkShaderModule m; V(vkCreateShaderModule(d,&mc,0,&m));
    VkComputePipelineCreateInfo cc={VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,.stage={VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,.stage=VK_SHADER_STAGE_COMPUTE_BIT,.module=m,.pName="main"},.layout=la}; VkPipeline p; V(vkCreateComputePipelines(d,0,1,&cc,0,&p));
    VkCommandBufferBeginInfo be={VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO}; V(vkBeginCommandBuffer(cb,&be)); vkCmdBindPipeline(cb,VK_PIPELINE_BIND_POINT_COMPUTE,p); vkCmdBindDescriptorSets(cb,VK_PIPELINE_BIND_POINT_COMPUTE,la,0,1,&se,0,0); vkCmdPushConstants(cb,la,VK_SHADER_STAGE_COMPUTE_BIT,0,64,i); vkCmdDispatch(cb,x,y,z); V(vkEndCommandBuffer(cb));
    VkSubmitInfo su={VK_STRUCTURE_TYPE_SUBMIT_INFO,.commandBufferCount=1,.pCommandBuffers=&cb}; V(vkQueueSubmit(qu,1,&su,0)); V(vkQueueWaitIdle(qu));
    FILE *f=fopen(c,"wb"); fwrite(o.p,1,o.n,f); fclose(f);
    vkDestroyPipeline(d,p,0); vkDestroyShaderModule(d,m,0); via(o); via(e); via(u); free(s); free(i);
  }
  return 0;
}

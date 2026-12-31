<script setup lang="ts">
import { ref, computed,watch, defineAsyncComponent } from 'vue';
import { FolderPlus, FolderOpen, RefreshCw, Settings2, ListChecks, BookOpen, Archive, ChevronRight } from 'lucide-vue-next';
import { ask } from '@tauri-apps/plugin-dialog';
import { invoke } from '@tauri-apps/api/core';
import { chooseProjectDirectory } from '../api';
import { projectName } from '../projects';
import type { WorkProject, Workspace } from '../types';
import ProjectTasks from './ProjectTasks.vue';
const ProjectReview=defineAsyncComponent(()=>import('./ProjectReview.vue'));
import ProjectResources from './ProjectResources.vue';
import ProjectMigration from './ProjectMigration.vue';

const props=defineProps<{ project?:WorkProject;workspace:Workspace|null;error:string }>();
const emit=defineEmits<{add:[];refresh:[];connect:[];reload:[]}>();
const panel=ref<InstanceType<typeof ProjectTasks>>();
const tab=ref<'tasks'|'review'|'settings'|'migration'>('tasks');
const message=ref('');
const resource=computed(()=>props.workspace?.projects?.find(p=>p.root===props.project?.root));
function showTasks(){tab.value='tasks';message.value=''}
watch(()=>props.project?.id,()=>{if(tab.value!=='migration')showTasks()});
defineExpose({showTasks});
async function revise(move:boolean){
 const p=props.project;if(!p)return;
 try{
  const root=move?await chooseProjectDirectory():null;
  if(move&&!root)return;
  const action=move?'将工作目录改为 '+root+'？旧目录的记忆资源不会自动转移。':p.archived?'恢复此项目？':'归档后，任务与历史仍可查看，停止上报及规则提示。继续吗？';
  if(!await ask(action,{title:"项目设置",kind:"warning"}))return;
  await invoke('project_revise',{id:p.id,revision:p.revision,root,archived:move?p.archived:!p.archived});
  emit('refresh'); showTasks();
 }catch(e){message.value=String(e)}
}
</script>
<template>
<div class="workbench-shell task-center">
 <header class="workbench-topbar glass-surface">
  <div class="workbench-identity"><h1>{{ project ? projectName(project) : '项目中心' }}</h1>
   <p class="repository-subtitle" v-if="project" :title="project.root">{{ project.root }}</p>
  </div>
  <div class="workbench-topbar-actions">
   <span class="mode" v-if="project">{{ project.archived?'已归档':resource?'已连接记忆':'仅任务' }}</span>
   <button class="button" @click="emit('add')"><FolderPlus :size="15"/>登记目录</button>
   <button class="icon-button" aria-label="刷新项目任务" @click="emit('refresh');panel?.refresh()"><RefreshCw :size="16"/></button>
  </div>
 </header>
 <div class="center-tabs">
  <button :class="{chosen:tab==='tasks'}" @click="showTasks"><ListChecks :size="16"/>项目任务</button>
  <button :disabled="!project || project.archived" :class="{chosen:tab==='review'}" @click="tab='review'"><BookOpen :size="16"/>项目改进</button>
  <button :disabled="!project" :class="{chosen:tab==='settings'}" @click="tab='settings'"><Settings2 :size="16"/>项目设置</button>
  <button :class="{chosen:tab==='migration'}" @click="tab='migration'"><Archive :size="16"/>迁移核对</button>
 </div>
 <p v-if="error||message" class="inline-error" role="alert">{{error||message}}</p>
 <ProjectMigration v-if="tab==='migration'" :workspace="workspace" @refresh="emit('refresh')" />
 <section v-else-if="!project" class="center-start glass-surface">
  <div class="start-symbol"><FolderOpen :size="34"/></div>
  <h2>从一个工作目录开始</h2>
  <p>登记本机目录，就能规划阶段、跟踪进度和验收任务。<br>不需要 Git、记忆库或模型配置。</p>
  <button class="button primary" @click="emit('add')"><FolderPlus :size="16"/>登记首个项目</button>
  <button class="text-button" @click="tab='migration'">从旧记忆库核对任务 <ChevronRight :size="15"/></button>
 </section>
 <section v-else-if="tab==='settings'" class="center-scroll">
   <div class="center-card glass-surface"><h2>工作目录</h2><p>{{project.root}}</p>
    <div class="center-actions"><button class="button" @click="revise(true)">重新定位</button><button class="button" @click="revise(false)">{{project.archived?'恢复项目':'归档项目'}}</button></div>
   </div>
   <ProjectResources v-if="!project.archived" :project="project" :workspace="workspace" :binding="resource" @connect="emit('connect')" @reload="emit('reload')" />
 </section>
 <ProjectReview v-else-if="tab==='review'&&!project.archived" :key="project.id" :project-id="project.id"/>
 <ProjectTasks v-show="tab==='tasks'" v-if="project" :key="project.id" ref="panel" :project-id="project.id" :archived="project.archived"/>
</div>
</template>
<style>
.task-center .workbench-identity {min-width:0;flex:1}
.task-center .workbench-identity h1{overflow:hidden;text-overflow:ellipsis;max-width:100%}
.task-center .center-card{flex-shrink:0}
.task-center .center-tabs{flex-shrink:0}
@container (max-width:700px){
 .task-center .workbench-identity{flex-direction:column;gap:3px;align-items:start}
 .task-center .repository-subtitle{max-width:100%;margin:0}
 .task-center .mode{display:none}
 .task-center .center-tabs button{padding:8px 6px}
}
.task-center .repository-subtitle {white-space:nowrap;overflow:hidden;text-overflow:ellipsis;display:block}
.task-center .mode,.task-center .badge {color:var(--accent-text);background:var(--soft);padding:5px 10px;border-radius:20px;font-size:12px;white-space:nowrap}
.center-tabs,.center-actions{display:flex;align-items:center;gap:8px;flex-wrap:wrap}
.center-tabs{border-bottom:1px solid var(--line);padding:0 4px}
.center-tabs button{border:0;border-bottom:2px solid transparent;display:flex;align-items:center;gap:6px;padding:9px 12px;background:none;color:var(--muted);font-weight:500;font-size:13px}
.center-tabs button.chosen{border-color:var(--accent);color:var(--accent-text);font-weight:650}
.center-scroll{flex:1;min-height:0;overflow:auto;padding:0 3px 25px;display:flex;flex-direction:column;gap:14px}
.center-card{padding:22px 24px;border-radius:var(--radius-panel);display:grid;gap:14px;min-width:0;}
.center-card h2,.center-start h2{font-size:17px;font-weight:640;margin:0}
.center-card p,.center-start p{color:var(--muted);line-height:1.7;overflow-wrap:anywhere;margin:0}
.center-start{flex:1;border-radius:var(--radius-panel);display:flex;flex-direction:column;align-items:center;justify-content:center;gap:16px;text-align:center;padding:25px;overflow:auto}
.start-symbol{width:70px;height:70px;background:var(--soft);color:var(--accent);display:grid;place-items:center;border-radius:22px;margin-bottom:6px}
.task-center select,.task-center input:not([type=checkbox],[type=range]),.task-center textarea{min-width:0;border:1px solid var(--line);border-radius:8px;padding:8px 10px;background:var(--bg);color:var(--fg);font:inherit}
.task-center select{max-width:100%}
.task-center textarea{width:100%;resize:vertical;line-height:1.55}
.task-center label{line-height:1.6}
.task-center .center-card label{display:grid;gap:5px}
.task-center .center-card label.checkline{display:flex;align-items:center;gap:8px}
.task-center .center-card strong{overflow-wrap:anywhere}
.task-center .center-row{border-top:1px solid var(--line);padding-top:13px;display:grid;gap:8px}
.task-center .center-card .inline-error{color:var(--danger,#b24a32)}
</style>
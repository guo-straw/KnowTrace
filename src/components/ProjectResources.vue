<script setup lang="ts">
import { ref, watch } from 'vue';
import { invoke } from '@tauri-apps/api/core';
import { ask } from '@tauri-apps/plugin-dialog';
import { saveProject } from '../api';
import type { WorkProject, Workspace, Project } from '../types';
type Permission = {target:string; canRead:boolean; canArchive:boolean; canReview:boolean; generation:number; start:string};
const props=defineProps<{project:WorkProject; workspace:Workspace|null; binding?:Project}>();
const emit=defineEmits<{connect:[];reload:[]}>();
const list=ref<Permission[]>([]);
const git=ref(false),folder=ref(true),basis=ref<'git'|'folder'>('folder');
const busy=ref(false),error=ref(''),notice=ref('');
let sequence=0;
async function access(save=false,unlink=false){
 const id=++sequence;
 const workspace=props.workspace?.root;
 error.value='';notice.value='';
 if (!workspace || !props.binding){list.value=[];return}
 busy.value=true;
 try{
  const next=await invoke<Permission[]>('project_access',{workspace,projectId:props.project.id,items:save?list.value:null,unlink});
  if(id!==sequence)return;
  list.value=next;
  if(save){notice.value=unlink?'已解除关联':'授权已更新';emit('reload')}
 }catch(e){error.value=String(e)}finally{busy.value=false}
}
watch(()=>[props.project.id,props.workspace?.root,props.binding?.gitId,props.binding?.folderId],()=>{
 git.value=!!props.binding?.gitId;folder.value=!props.binding||!!props.binding.folderId;
 basis.value=git.value&&props.binding?.defaultId===props.binding?.gitId?'git':'folder';void access()
},{immediate:true});
async function connect(){
 if(!await ask('新资源将允许项目检索和归档，复盘默认关闭。确认连接到当前记忆库？',{title:'连接记忆资源'}))return;
 busy.value=true;error.value='';
 try{
  await saveProject({root:props.project.root,git:git.value,folder:folder.value,defaultBasis:git.value&&folder.value?basis.value:git.value?'git':'folder'});
  emit('reload')
 }catch(e){error.value=String(e)}finally{busy.value=false}
}
async function unlink(){
 if(await ask('解除后停止项目自动检索和归档，保留原记忆和任务历史。',{title:'解除关联',kind:'warning'}))await access(true,true)
}
</script>
<template>
 <div class="center-card glass-surface">
  <h2>记忆资源</h2>
  <p v-if="!workspace">连接记忆库后，可以按目录或 Git 仓库管理记忆。项目任务始终保存在本机。</p>
  <button v-if="!workspace" class="button" @click="emit('connect')">选择记忆库</button>
  <template v-else>
   <p>当前库　{{workspace.root}}</p>
   <div class="center-actions">
    <label class="checkline"><input type="checkbox" v-model="folder"/>本机目录</label>
    <label class="checkline"><input type="checkbox" v-model="git"/>Git 仓库</label>
    <select v-if="git&&folder" v-model="basis" aria-label="默认写入位置"><option value="folder">默认写入目录</option><option value="git">默认写入 Git</option></select>
    <button class="button" :disabled="busy||(!folder&&!git)" @click="connect">{{binding?'重新确认关联':'连接资源'}}</button>
   </div>
   <div class="center-row" v-for="item in list" :key="item.target">
    <strong>{{binding?.gitId===item.target?'Git 仓库':'本机目录'}} {{binding?.defaultId===item.target?'· 默认归档':''}}</strong>
    <p>{{item.target}}</p>
    <div class="center-actions">
     <label class="checkline"><input type="checkbox" v-model="item.canRead" @change="!item.canRead && (item.canReview=false)"/>项目检索</label>
     <label class="checkline"><input type="checkbox" v-model="item.canArchive"/>自动归档</label>
     <label class="checkline"><input type="checkbox" v-model="item.canReview" :disabled="!item.canRead"/>允许复盘</label>
    </div>
    <p>本次授权自 {{new Date(item.start).toLocaleString()}} 起生效</p>
   </div>
   <div class="center-actions" v-if="binding">
    <button class="button primary" :disabled="busy||!list.length" @click="access(true)">保存权限</button>
    <button class="button" :disabled="busy" @click="unlink">解除关联</button>
    <p v-if="!list.length&&!busy">旧关联需重新确认才可使用。</p>
   </div>
  </template>
  <p class="inline-error" v-if="error">{{error}}</p><p role="status" v-if="notice">{{notice}}</p>
 </div>
</template>

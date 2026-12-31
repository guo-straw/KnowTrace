<script setup lang="ts">
import {ref,onMounted} from 'vue';
import {invoke} from '@tauri-apps/api/core';
import type {Workspace} from '../types';
import {chooseWorkspace} from '../api';
const props=defineProps<{workspace:Workspace|null}>();
const emit=defineEmits<{refresh:[]}>();
interface Snapshot {id:string;action:string;at:string;path:string;events:number;delta:number;reports:number;history:number}
interface Imported {id:string;title:string;updatedAt:string;stages:{name:string;progress:number;weight:number|null;owner:string|null}[];reports:{seq:number;stage:string;agent:string;progress:number;at:string;message:string}[];current:[number,string,string,number,string,string][]}
interface Preview {version:string;source:string;counts:number[];applied?:boolean;imported?:number;reused:number;conflicts:number;projects:{root:string;counts:number[];alreadyApplied:boolean;conflicts:number;tasks:Imported[]}[]}
const data=ref<Preview>();const error=ref('');const busy=ref(false);const stopped=ref(false);const keep=ref(false);
const trusted=ref(false);
const snapshots=ref<Snapshot[]>([]),result=ref<Snapshot>(),selected=ref('');
async function listBackups(){
 snapshots.value=await invoke<Snapshot[]>('project_backup',{action:'list',backup:null});
 selected.value=snapshots.value[0]?.id??'';
}
async function backup(action:'create'|'restore'|'recover'){
 busy.value=true;error.value='';
 try{
  result.value=await invoke<Snapshot>('project_backup',{action,backup:selected.value||null});
  if(action==='create')await listBackups()
 }catch(e){error.value=String(e)}finally{busy.value=false}
}
onMounted(()=>listBackups().catch(e=>error.value=String(e)));
const labels=['项目','任务','阶段','上报','交接'];
async function check(current=false,apply=false){
 error.value='';busy.value=true;
 try{
 const root=apply?data.value?.source:current?props.workspace?.root:await chooseWorkspace();
 if(!root)return;
 const expected=apply?data.value?.version:null;
 data.value=await invoke<Preview>('project_migration',{root,expected,keepCurrent:keep.value,trusted:trusted.value});
 stopped.value=keep.value=trusted.value=false;
 if(apply)emit('refresh');
 }catch(e){error.value=String(e);data.value=undefined}finally{busy.value=false}
}
</script>
<template>
<section class="center-scroll">
<div class="center-card glass-surface"><h2>核对旧库中的项目任务</h2>
<p>先选择旧记忆库根目录，核对项目与历史。导入只写入独立项目库，保留原库，不会自动连接记忆或恢复权限。</p>
<div class="center-actions"><button class="button primary" :disabled="busy" @click="check()">选择旧库预览</button>
<button v-if="workspace" class="button" :disabled="busy" @click="check(true)">预览当前库</button></div><p role="alert" v-if="error" class="inline-error">{{error}}</p>
</div>
<div v-if="data" class="center-card glass-surface">
<strong>{{data.source}}</strong><div class="center-actions"><span class="badge" v-for="(v,i) in data.counts" :key="i">{{labels[i]}} {{v}}</span></div>
<details v-for="item in data.projects" :key="item.root" class="center-row"><summary>{{item.root}} · {{item.counts[1]}} 项任务 {{item.alreadyApplied?'已导入':item.conflicts?'存在分叉':''}}</summary>
<details class="center-row" v-for="task in item.tasks" :key="task.id"><summary>{{task.title}} · {{new Date(task.updatedAt).toLocaleString()}}</summary>
<p v-for="(stage,index) in task.stages" :key="index">{{stage.name}} · {{stage.progress}}% · 权重 {{stage.weight??'均分剩余'}} · {{stage.owner??'未领取'}}</p>
<strong>旧库报告 · {{task.reports.length}}</strong>
<p v-for="r in task.reports" :key="r.seq">#{{r.seq}}　{{r.agent}} · {{r.stage}} · {{r.progress}}%　{{new Date(r.at).toLocaleString()}}<br/>{{r.message}}</p>
<strong v-if="task.current.length">当前报告 · {{task.current.length}}</strong>
<p v-for="r in task.current" :key="r[0]">#{{r[0]}}　{{r[2]}} · {{r[1]}} · {{r[3]}}%　{{new Date(r[4]).toLocaleString()}}<br/>{{r[5]}}</p>
</details></details>
<p v-if="data.applied">核对完成。本次新增 {{data.imported??0}} 项任务，已导入的快照不会重复写入。</p>
<template v-else-if="data.projects.length>data.reused">
<label v-if="data.conflicts" class="checkline"><input v-model="keep" type="checkbox">有 {{data.conflicts}} 份同编号任务。确认以当前项目为主，其他分支仅保存历史，不激活凭据。</label>
<label class="checkline"><input v-model="trusted" type="checkbox">确认是本机可信旧库，沿用无冲突任务的有效领取。跨机恢复请留空，重新接手。</label>
<label class="checkline"><input v-model="stopped" type="checkbox">已停止旧端写入并核对目录和数量</label>
<div><button class="button primary" :disabled="!stopped||busy||!!data.conflicts&&!keep" @click="check(false,true)">确认导入</button></div></template>
<p v-else>没有需要新增的任务快照。</p>
</div>
<div class="center-card glass-surface">
<h2>独立备份与恢复核对</h2>
<p>备份本机全部项目、任务历史和改进记录。副本不带领取或编辑凭据，试点与规则暂停。恢复只生成隔离副本，当前数据不变。</p>
<div class="center-actions"><button class="button" :disabled="busy" @click="backup('create')">新建备份</button>
<select v-if="snapshots.length" v-model="selected" aria-label="选择备份"><option v-for="s in snapshots" :key="s.id" :value="s.id">{{new Date(s.at).toLocaleString()}} · {{s.events}} 条事件</option></select></div>
<div class="center-actions" v-if="selected"><button class="button" :disabled="busy" @click="backup('restore')">恢复到隔离目录</button><button class="button" :disabled="busy" @click="backup('recover')">核对并带上后续记录</button></div>
<p v-if="selected">核对通过后可一并恢复当前库的新增任务和报告。如同一历史发生分叉，停止合并。</p>
<p role="status" v-if="result">已{{result.action==='create'?'备份':'恢复'}} {{result.events}} 条事件、{{result.reports}} 份报告和 {{result.history}} 份旧库报告记录。{{result.action==='recover'?'其中新增事件 '+result.delta+' 条。':''}}<br/>{{result.path}}</p>
</div>
</section>
</template>
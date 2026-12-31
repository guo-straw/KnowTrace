<script setup lang="ts">
import {computed,ref,onMounted} from 'vue';
import {invoke} from '@tauri-apps/api/core';
import {ask} from '@tauri-apps/plugin-dialog';
import {projectTasks} from '../api';
import type {ProjectTask} from '../types';
interface Source{task:string;report?:number;event?:number;label:string;body:string}
interface Draft extends Pick<Source,'task'|'event'|'report'>{issue:string;cause:string;trigger:string;exclude:string;activity:string;advice:string}
interface Group{n:number;f:number;z:number;u:number;costKnown:number;waitKnown:number}
interface Rule{
 id:string;version:number;status:string;draft:Draft|null;
 evaluation?:{positive:number;negative:number;truePositive:number;falsePositive:number;blind:number;valid:number;gain:number;loss:number;passed:boolean;matchPassed:boolean;errors:string[];regressions:{id:string;checks:string[]}[]};
 trial?:{start:string;stop:string;deadline:string;token:string;roster:{id:string;arm:string;title:string}[];limits:typeof limits.value};
 outcomes?:{a:Group;c:Group;passed:boolean;pending:number;head:number;continuous:boolean;lower:number;upper:number;denominator:number;extraCents:number|null;extraMsTimesTwo:number};
 observations?:{id:string;task:string;at:string;result:string;feedback?:{rating:string;used:string}}[]
}
const props=defineProps<{projectId:string}>();
const tasks=ref<ProjectTask[]>([]),rules=ref<Rule[]>([]),error=ref(''),busy=ref(false),creating=ref(false),choice=ref(0);
const activities:Record<string,string>={implement:'开发',review:'评审',test:'测试',debug:'排查'};
const statuses:Record<string,string>={draft:'经验草稿',evaluated:'已评估',prepared:'待确认名单',trial:'试点观察',live:'已发布',paused:'已暂停',withdrawn:'已撤回',invalid:'来源已失效'};
const events:Record<string,string>={accepted:'人工通过',returned:'退回',reopened:'重开',feedback:'反馈'};
const sources=computed(()=>tasks.value.flatMap(t=>{
 const items:Source[]=t.history.map(r=>({task:t.id,report:r.seq,label:t.title+' · 报告 #'+r.seq,body:r.message}));
 for(const e of t.events.filter(e=>!!events[e.kind])){
   items.push({task:t.id,event:e.seq,label:t.title+' · '+events[e.kind]+' #'+e.seq,body:e.snapshot.detail?.reason||e.snapshot.detail?.message||e.snapshot.title})
 }
 return items
}));
const blank=()=>({memory:'',issue:'',cause:'',trigger:'',exclude:'',activity:'review',advice:''});
const form=ref(blank()),selected=ref(''),samples=ref(''),ids=ref<string[]>([]);
const limits=ref({benefit:5,cents:15,ms:1000,pricing:''});
const selectedRule=computed(()=>rules.value.find(r=>r.id===selected.value));
const eligible=computed(()=>tasks.value.filter(t=>t.needsReview&&t.id!==selectedRule.value?.draft?.task&&!['completed','review'].includes(t.status)&&!t.events.some(e=>['migrated','review_requested','accepted','auto_completed'].includes(e.kind))));
const sampleExample=JSON.stringify([{id:'工单编号',text:'当时的任务标题和描述',expected:true,activity:'review',blind:true,checks:['X','Y'],missA:['X'],missC:[],evidence:'匿名评分表编号'}],null,2);
const report=ref(''),subject=ref(''),rating=ref('有帮助'),used=ref('未知');
const recordExample='{"rework":false,"cents":120,"ms":800,"proof":"复核依据与计量记录"}';
const percent=(n:number,d:number)=>d?(100*n/d).toFixed(1)+'%':'未知';
const sourceOf=(d:Draft)=>sources.value.find(s=>s.task===d.task&&s.event===d.event&&s.report===d.report);
const date=(s:string)=>new Date(s).toLocaleString();
async function run(action:string,detail:Record<string,unknown>={},confirm=''){
 if(confirm&&!await ask(confirm,{title:'项目改进',kind:'warning'}))return;
 error.value='';busy.value=true;
 try{
   if(action==='list')tasks.value=await projectTasks(props.projectId);
   if(action==='evaluate')detail.samples=JSON.parse(samples.value);
   if(action==='record')detail.record=JSON.parse(report.value);
   if(action==='draft'){
    const s=sources.value[choice.value];
    detail.draft={...form.value,issue:form.value.issue.trim()||s.task,task:s.task,event:s.event,report:s.report}
   }
   rules.value=await invoke<Rule[]>('project_review',{projectId:props.projectId,input:{action,id:selected.value,...detail}});
   if(action==='draft'){creating.value=false;form.value=blank();selected.value=rules.value[0]?.id??''}
   if(!selectedRule.value)selected.value=rules.value[0]?.id??'';
   if(action==='evaluate')samples.value='';
   if(action==='record')report.value='';
 }catch(e){error.value=String(e)}finally{busy.value=false}
}
onMounted(()=>run('list'));
</script>
<template>
<section class="center-scroll review">
 <div class="center-card glass-surface">
  <div class="center-actions"><h2>从任务记录提炼经验</h2><button class="button" :disabled="busy" @click="run('list')">刷新</button>
   <button class="button primary" :disabled="busy||!sources.length" @click="creating=!creating">{{creating?'收起草稿':'新建经验'}}</button>
  </div>
  <p v-if="!sources.length">暂无可复盘的记录。先在项目任务中上报进度，或记录一次验收、退回或反馈。</p>
  <p v-else>选择一份报告或决定，写下下次应检查的事项。草稿仅保存在本机，不会修改项目文件或调用模型。</p>
  <p v-if="error" class="inline-error" role="alert">{{error}}</p>
  <form v-if="creating&&sources.length" @submit.prevent="run('draft')">
   <label>复盘依据<select v-model="choice"><option v-for="(s,i) in sources" :key="i" :value="i">{{s.label}}</option></select></label>
   <blockquote>{{sources[choice]?.body}}</blockquote>
   <label>事项编号<input v-model="form.issue" placeholder="默认使用任务编号，跨任务的同一事项请填写相同编号"/></label>
   <label>关联记忆编号（可选）<input v-model.trim="form.memory" placeholder="需在项目设置中单独允许复盘，授权变化后停止使用"/></label>
   <label>原因与经验<textarea required v-model="form.cause" rows="2"/></label>
   <div class="rule-grid">
    <label>适用活动<select v-model="form.activity"><option v-for="(name,key) in activities" :value="key" :key="key">{{name}}</option></select></label>
    <label>标题或描述包含<input required v-model.trim="form.trigger" placeholder="填写连续关键词"/></label>
    <label>排除词<input v-model.trim="form.exclude" placeholder="多个词用逗号分隔"/></label>
   </div>
   <label>建议检查项<textarea required maxlength="320" v-model.trim="form.advice" rows="2" placeholder="写出一条可操作、能核对的检查建议"/></label>
   <div><button class="button primary" :disabled="busy">保存经验与候选规则</button></div>
  </form>
 </div>
 <div v-if="rules.length" class="center-card glass-surface">
  <label>候选规则与版本<select v-model="selected" @change="ids=[];samples='';subject=''"><option v-for="r in rules" :key="r.id" :value="r.id">V{{r.version}} · {{statuses[r.status]}}　{{r.draft?.trigger}}</option></select></label>
  <div v-if="selectedRule?.status==='invalid'" class="center-row"><p>关联资料或权限发生变化，原建议已停用。请核对后另建经验。</p><button class="button" @click="run('withdraw',{},'确认撤回失效的经验？')">撤回经验</button></div>
  <template v-if="selectedRule?.draft">
   <h2>{{selectedRule.draft.advice}}</h2>
   <p>{{activities[selectedRule.draft.activity]}} · 包含「{{selectedRule.draft.trigger}}」 · 排除 {{selectedRule.draft.exclude||'无'}}</p>
   <p>{{selectedRule.draft.cause}}</p>
   <details><summary>{{sourceOf(selectedRule.draft)?.label||'原始记录待核对'}}</summary><blockquote>{{sourceOf(selectedRule.draft)?.body}}</blockquote></details>
   <div v-if="selectedRule.status==='draft'" class="center-row">
    <strong>封存验证与人工盲评</strong>
    <p>导入独立、已脱敏的验证事项。每个编号只可使用一次。正反例各至少 20 项，有效配对至少 15 组。未完成盲评请保留空值。</p>
    <details><summary>查看 JSON 数组格式</summary><pre>{{sampleExample}}</pre>
     <p>expected 表示应提示，hard 表示禁止触发。blind 标记预选盲评。checks 为适用检查项，missA 和 missC 分别记录同条件下基线与候选答复的遗漏编号。缺评时省略对应字段。evidence 填写评分依据。</p></details>
    <textarea v-model="samples" rows="4" spellcheck="false" aria-label="封存验证集" placeholder="粘贴验证集 JSON 数组"/>
    <div><button class="button" :disabled="!samples.trim()||busy" @click="run('evaluate',{},'确认输入已冻结，匿名评分完成且没有复用提炼事项？本次评估后验证集不能再次用于新候选。')">冻结并评估</button></div>
   </div>
   <div class="center-row" v-if="selectedRule.evaluation">
    <strong>{{selectedRule.evaluation.passed?'可准备试点':'仅供内部预览'}}</strong>
    <p>精确率 {{percent(selectedRule.evaluation.truePositive,selectedRule.evaluation.truePositive+selectedRule.evaluation.falsePositive)}}　召回率 {{percent(selectedRule.evaluation.truePositive,selectedRule.evaluation.positive)}}　误触率 {{percent(selectedRule.evaluation.falsePositive,selectedRule.evaluation.negative)}}</p>
    <p>有效配对 {{selectedRule.evaluation.valid}} / {{selectedRule.evaluation.blind}}　净改善 {{percent(selectedRule.evaluation.gain-selectedRule.evaluation.loss,selectedRule.evaluation.valid)}}　禁用场景误触 {{selectedRule.evaluation.errors.length}}</p>
    <p v-for="item in selectedRule.evaluation.regressions" :key="item.id" class="inline-error">{{item.id}} 新增关键遗漏 {{item.checks.join('、')}}</p>
   </div>
   <div v-if="selectedRule.status==='evaluated'&&selectedRule.evaluation?.passed" class="center-row">
    <strong>冻结试点条件 · 已选 {{ids.length}} / {{eligible.length}}</strong>
    <p>每个独立事项只选一个主任务。试用 14 天，每次提验后观察 168 小时，停发 7 天后核对。两组各项覆盖至少 90%，须完成 20 项复核。</p>
    <label v-for="task in eligible" class="checkline" :key="task.id"><input type="checkbox" :value="task.id" v-model="ids"/>{{task.title}}</label>
    <div class="rule-grid"><label>最低改善（百分点）<input type="number" min="1" v-model.number="limits.benefit"/></label><label>增费上限（分）<input type="number" min="0" v-model.number="limits.cents"/></label><label>等待增量上限（毫秒）<input type="number" min="0" v-model.number="limits.ms"/></label></div>
    <label>币种、计价版本和计量依据<input v-model="limits.pricing"/></label>
    <div><button class="button" :disabled="ids.length<20||!limits.pricing||busy" @click="run('prepare',{ids,limits})">核对名单和分组</button></div>
   </div>
   <div class="center-row" v-if="selectedRule.trial">
    <details><summary>试点名单 · {{selectedRule.trial.roster.length}} 项</summary><p v-for="t in selectedRule.trial.roster" :key="t.id">{{t.arm}}　{{t.title}}</p></details>
    <div class="center-actions" v-if="selectedRule.status==='prepared'">
     <button class="button primary" @click="run('start',{token:selectedRule.trial.token},'确认名单、分组和计量条件，启用 14 天限时试用？')">复核并启用</button>
     <button class="button" @click="run('reset')">重选名单</button></div>
    <p v-if="selectedRule.trial.stop">停发 {{date(selectedRule.trial.stop)}}　复核截止 {{date(selectedRule.trial.deadline)}}</p>
    <template v-if="selectedRule.outcomes">
     <p v-for="arm in (['a','c'] as const)" :key="arm">{{arm.toUpperCase()}} 组共 {{selectedRule.outcomes[arm].n}} 项，返工 {{selectedRule.outcomes[arm].f}}，无返工 {{selectedRule.outcomes[arm].z}}，未知 {{selectedRule.outcomes[arm].u}}，费用完整 {{selectedRule.outcomes[arm].costKnown}}，等待完整 {{selectedRule.outcomes[arm].waitKnown}}</p>
     <p>项目事件截至 #{{selectedRule.outcomes.head}}，{{selectedRule.outcomes.continuous?'序号连续':'存在缺口'}}。观察中 {{selectedRule.outcomes.pending}} 项。</p>
     <p>改善范围 {{(selectedRule.outcomes.lower/selectedRule.outcomes.denominator).toFixed(2)}} 至 {{(selectedRule.outcomes.upper/selectedRule.outcomes.denominator).toFixed(2)}} 个百分点</p>
     <p>费用均值增量上界 {{selectedRule.outcomes.extraCents===null?'未知':(selectedRule.outcomes.extraCents/selectedRule.outcomes.denominator).toFixed(2)+' 分'}}　等待中位数增量上界 {{selectedRule.outcomes.extraMsTimesTwo>10000000000?'未知':selectedRule.outcomes.extraMsTimesTwo/2+' 毫秒'}}</p>
     <button v-if="selectedRule.status==='paused'&&selectedRule.outcomes.passed" class="button" @click="run('resume',{head:selectedRule.outcomes.head,token:selectedRule.trial.token},'重新核对评估和来源并恢复曾发布的版本？')">恢复已发布版本</button>
     <template v-if="selectedRule.status==='trial'">
      <label>人工复核<select v-model="subject"><option value="">选择已满观察期的任务</option><option v-for="t in selectedRule.trial.roster" :key="t.id" :value="t.id">{{t.title}}</option></select></label>
      <p>填写是否同因返工、费用（分）、合并重叠区间后的总等待（毫秒）和依据。缺失数据留空，只有可证明的上界可填写 maxCents 或 maxMs。</p>
      <textarea v-model="report" rows="2" :placeholder="recordExample" aria-label="复核数据"/>
      <div class="center-actions">
       <button class="button" :disabled="!subject||!report" @click="run('record',{task:subject,token:selectedRule.trial.token})">保存复核</button>
       <button class="button primary" :disabled="!selectedRule.outcomes.passed" @click="run('publish',{head:selectedRule.outcomes.head,token:selectedRule.trial.token},'确认评估结果和发布范围，在本项目启用这条建议？')">确认发布</button>
      </div>
     </template>
    </template>
   </div>
   <details v-if="selectedRule.observations?.length"><summary>观察记录 · {{selectedRule.observations.length}} 次</summary>
    <div class="center-row" v-for="o in selectedRule.observations" :key="o.id">
     <p>{{date(o.at)}} · {{tasks.find(t=>t.id===o.task)?.title}} · {{o.result==='offered'?'已返回，送达待核对':o.result==='control'?'对照组':'未匹配'}}</p>
     <div class="center-actions" v-if="o.result==='offered'"><span>{{o.feedback?.rating}} {{o.feedback?.used}}</span><select v-model="rating"><option>有帮助</option><option>无关</option><option>有误</option><option>暂不判断</option></select><select v-model="used"><option>已采用</option><option>未采用</option><option>未知</option></select>
      <button class="button" @click="run('feedback',{observation:o.id,feedback:{rating,used}})">保存本条反馈</button>
     </div>
    </div>
   </details>
   <div class="center-actions">
    <button v-if="['trial','live'].includes(selectedRule.status)" class="button" @click="run('pause',{},'确认停止返回这条建议？')">暂停建议</button>
    <button class="button" @click="run('withdraw',{},'撤回后停止使用这条经验，保留处理记录。继续吗？')">撤回经验</button>
   </div>
  </template>
 </div>
</section>
</template>
<style scoped>
.review form,.rule-grid{display:grid;gap:12px}
.rule-grid{grid-template-columns:repeat(auto-fit,minmax(155px,1fr))}
.review blockquote,.review pre{margin:6px 0;padding:12px 16px;line-height:1.7;white-space:pre-wrap;overflow-wrap:anywhere;background:var(--soft);border-left:3px solid var(--accent);border-radius:6px}
.review summary{cursor:pointer;color:var(--accent-text);font-weight:550}
.review .center-card>*{min-width:0}
</style>

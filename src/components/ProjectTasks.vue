<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import { invoke } from '@tauri-apps/api/core';
import { ArrowDown, ArrowUp, Check, ChevronDown, ListChecks, Pencil, Plus, X } from 'lucide-vue-next';
import { projectTasks, saveProjectTask, projectDecision } from '../api';
import { clientMarks } from '../client-marks';
import type { ProjectTask, TaskDraft, TaskStage } from '../types';

const props = defineProps<{ projectId: string; archived?:boolean }>();
const labels = { pending: '待领取', running: '进行中', review: '待验收', completed: '已完成' };
const brands = {
  codex: { color: '#268d75', icon: clientMarks.codex },
  gemini: { color: '#7362d4', icon: clientMarks.gemini },
  harness: { color: '#4d73e7', icon: clientMarks.harness },
  minimax: { color: '#df5479', icon: clientMarks.minimax },
  antigravity: { color: '#168daf', icon: clientMarks.antigravity },
};
function brand(name: string | null) {
  const key = name?.toLowerCase();
  if (key?.includes('deepseek')) return brands.harness;
  for (const id of Object.keys(brands) as (keyof typeof brands)[]) {
    if (key?.includes(id)) return brands[id];
  }
  return { color: name ? 'var(--accent)' : 'var(--faint)', icon: '' };
}
const dateFormat = new Intl.DateTimeFormat('zh-CN', {
  month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hour12: false,
});
const tasks = ref<ProjectTask[]>([]);
const loaded = ref(false);
const expanded = ref<string | null>(null);
const selected = ref<string | null>(null);
const current = computed(() => tasks.value.find(t => t.id === expanded.value));
const stage = computed(() => current.value?.stages.find(s => s.id === selected.value));
const records = computed(() => {
  const history = current.value?.history ?? [];
  const selectedStage = stage.value;
  if (!selectedStage) return history;
  return history.filter(r => r.stageId === selectedStage.id && r.agent === selectedStage.owner);
});
const error = ref('');
const activity=ref('implement');
const hint=ref('');
watch([expanded,activity],()=>hint.value='');
async function checkHints(task:ProjectTask){
 try{
 const result=await invoke<{items:{checkpoint:string}[]}>('project_review',{projectId:props.projectId,input:{action:'hints',taskId:task.id,activity:activity.value}});
 if(expanded.value===task.id)hint.value=result.items.map(i=>i.checkpoint).join(' · ')||'当前任务没有适用的建议';
 }catch{hint.value='建议暂不可用，任务仍可继续。'}
}
const formError = ref('');
const saving = ref(false);
const dialog = ref<HTMLDialogElement>();
const editing=ref<ProjectTask|null>(null);
const operation=ref<HTMLDialogElement>();
const op=ref<{task:ProjectTask; action:string; title:string; stage?:TaskStage;report?:boolean}>();
const note=ref('');
const percent=ref(0);
const issue=ref('');
const preview=ref(false);
const eventNames:Record<string,string>={created:'创建',claimed:'领取',handoff:'交接',renamed:'改名',reported:'上报',scope_changed:'范围变更',returned:'退回',reopened:'重开',feedback:'反馈',review_requested:'提请验收',accepted:'通过',auto_completed:'自动完成',migrated:'迁移'};
function begin(task:ProjectTask,action:string,title:string,stage?:TaskStage,report=false){
 op.value={task,action,title,stage,report};note.value='';percent.value=stage?.progress??0;issue.value='';formError.value='';operation.value?.showModal()
}
async function confirmOperation(){
 if(!op.value)return;
 const {task,action,stage,report}=op.value;
 saving.value=true;
 try{
  await projectDecision(task,action,note.value,issue.value.trim()||undefined,stage,report?percent.value:undefined);
  operation.value?.close();await refresh();
 }catch(e){formError.value=String(e)}finally{saving.value=false}
}
const summary=computed(()=>{
 const stages=draft.value.stages;
 const total=stages.reduce((sum,s)=>sum+(Number(s.weight)||0),0);
 const blank=stages.filter(s=>!s.weight).length;
 const share=blank?(100-total)/blank:0;
 return stages.map(s=>{const prior=editing.value?.stages.find(p=>p.id===s.id);return {name:s.name,share:s.weight||share,prior,progress:prior?.progress??0}});
});
const draft = ref<TaskDraft>({ title: '', description: '', needsReview: false, stages: [] });
const draftKey=()=> 'knowtrace.draft.'+props.projectId+'.'+(editing.value?.id??'new');
const recovered=ref(false);
const original=ref('');
watch(draft,()=>{
 if(!dialog.value?.open||saving.value)return;
 if(JSON.stringify(draft.value)===original.value){localStorage.removeItem(draftKey());return}
 localStorage.setItem(draftKey(),JSON.stringify({draft:draft.value,revision:editing.value?.taskRevision}));
},{deep:true});
function discardDraft(){
 localStorage.removeItem(draftKey());
 recovered.value=false;draft.value=JSON.parse(original.value);
}
let request = 0;
let timer: ReturnType<typeof setInterval>;

async function refresh() {
  const version = ++request;
  try {
    const result = await projectTasks(props.projectId);
    if (version !== request) return;
    tasks.value = result;
    if (!loaded.value) expanded.value = result[0]?.id ?? null;
    if (!stage.value) selected.value = null;
    loaded.value = true;
    error.value = '';
  } catch (cause) {
    if (version === request) error.value = String(cause);
  }
}
onMounted(() => {
  void refresh();
  timer = setInterval(() => { if (!document.hidden && !saving.value) void refresh(); }, 3000);
});
onUnmounted(() => { request++; clearInterval(timer); });
defineExpose({ refresh, edit });

function toggle(taskId: string, stageId?: string) {
  if (!stageId) {
    expanded.value = expanded.value === taskId ? null : taskId;
    selected.value = null;
    return;
  }
  selected.value = expanded.value === taskId && selected.value === stageId ? null : stageId;
  expanded.value = taskId;
}

function edit(task?: ProjectTask) {
  editing.value=task??null;preview.value=false;
  formError.value = '';
  draft.value = {
    title: task?.title ?? '', description: task?.description ?? '', needsReview: task?.needsReview ?? false,
    stages: task?.stages.map(({ id, name, weight }) => ({ id, name, weight })) ?? [],
  };
  original.value=JSON.stringify(draft.value);
  const saved=localStorage.getItem(draftKey());
  recovered.value=!!saved;
  if(saved){
    const value=JSON.parse(saved);
    if(value.revision===task?.taskRevision)draft.value=value.draft;
    else{
      recovered.value=false;
      formError.value='该任务有新修订，旧草稿未套用。原草稿内容为 '+JSON.stringify(value.draft);
    }
  }
  dialog.value?.showModal();
}
function move(index: number, step: number) {
  const stages = draft.value.stages;
  stages.splice(index + step, 0, ...stages.splice(index, 1));
}
async function save() {
  if(editing.value&&!preview.value){preview.value=true;return}
  saving.value = true;
  try {
    const stages = draft.value.stages.map(s => ({ ...s, weight: typeof s.weight === 'number' ? s.weight : null }));
    await saveProjectTask(props.projectId, editing.value, { ...draft.value, stages });
    localStorage.removeItem(draftKey());
    dialog.value?.close();
    await refresh();
    expanded.value = editing.value?.id ?? tasks.value[0]?.id ?? null;
    selected.value = null;
  } catch (cause) {
    formError.value = String(cause);
  } finally { saving.value = false; }
}
function stageTitle(s: TaskStage) {
  return [s.name, s.owner ? s.owner + ' #' + s.assignmentId : '待领取', s.progress + '%', '权重 ' + Number(s.share.toFixed(2)) + '%'].join(' · ');
}
</script>

<template>
  <section class="task-panel" aria-label="项目任务">
    <div class="task-actions">
      <span>全部任务 <b>{{ tasks.length }}</b></span>
      <button class="button primary" v-if="!archived" data-testid="task-create" @click="edit()"><Plus :size="15" />新建任务</button>
    </div>
    <p v-if="error" role="alert">{{ error }}</p>
    <div v-else-if="loaded && !tasks.length" class="task-empty glass-surface">
      <ListChecks :size="32" /><strong>暂无项目任务</strong>
    </div>
    <article v-for="task in tasks" :key="task.id" class="task-card glass-surface" :aria-label="task.title">
      <header class="task-head">
        <h2>{{ task.title }}</h2>
        <span class="task-state" :class="task.status">{{ labels[task.status] }}</span>
        <button v-if="!archived" class="icon-button" :aria-label="'编辑任务 ' + task.title" @click="edit(task)"><Pencil :size="15" /></button>
        <div class="task-total">总进度 <strong>{{ task.progress }}%</strong></div>
      </header>
      <p v-if="task.description" class="task-description">{{ task.description }}</p>
      <div class="task-strip">
        <div v-if="task.stages.length" class="task-stages" role="group" aria-label="按阶段查看进度"
          :class="{ compact: task.stages.some(s => s.share < 15) }"
          :style="{ '--columns': task.stages.map(s => 'minmax(0,' + s.share + 'fr)').join(' ') }">
          <div class="task-track">
            <button v-for="s in task.stages" :key="s.id" class="task-block" :class="{ unclaimed: !s.owner }"
              :style="{ '--agent': brand(s.owner).color }" :data-stage-id="s.id" :title="stageTitle(s)"
              :aria-label="stageTitle(s)" :aria-pressed="task.id === expanded && selected === s.id"
              @click="toggle(task.id, s.id)"><span :style="{ width: s.progress + '%' }" /></button>
          </div>
          <div class="stage-labels">
            <button v-for="s in task.stages" :key="s.id" class="stage-label" :style="{ '--agent': brand(s.owner).color }"
              :title="stageTitle(s)" :aria-pressed="task.id === expanded && selected === s.id" @click="toggle(task.id, s.id)">
              <span class="stage-title"><span>{{ s.name }}</span><b>{{ s.progress }}%</b></span>
              <span class="stage-owner">
                <img v-if="brand(s.owner).icon" :src="brand(s.owner).icon" alt="" /><i v-else />
                <span>{{ s.locked ? "已锁定 · "+(s.owner||"已完成") : s.owner || "待领取" }}</span>
              </span>
            </button>
          </div>
        </div>
        <span v-else class="task-planning">待 AI 领取并划分阶段</span>
        <button class="icon-button task-fold" :aria-expanded="expanded === task.id" :aria-label="expanded === task.id ? '收起进度详情' : '展开进度详情'" @click="toggle(task.id)">
          <ChevronDown :size="18" />
        </button>
      </div>
      <div v-if="!archived" class="work-actions">
        <button v-if="task.status==='review'" class="button primary" :disabled="saving" @click="begin(task,'accept','确认验收')"><Check :size="15"/>确认验收</button>
        <button v-if="task.status==='review'||task.status==='completed'" class="button" @click="begin(task,'rework',task.status==='review'?'退回整改':'重开任务')">{{ task.status==='review'?'退回整改':'重开' }}</button>
        <button class="text-button" @click="begin(task,'feedback','记录反馈')">记录反馈</button>
        <span>计划 {{task.planRevision}} · 修订 {{task.taskRevision}}</span>
      </div>
      <section v-if="expanded === task.id" class="task-details" aria-label="进度详情">
        <header aria-live="polite">
          <h3>进度详情</h3>
          <span>{{ stage?.name ?? '全部阶段' }}<template v-if="stage?.owner"> · {{ stage.owner }}</template> · {{ records.length }} 条</span>
          <button v-if="stage" class="clear-filter" @click="selected = null">全部阶段</button>
        </header>
        <div v-if="!archived" class="work-actions">
          <template v-for="s in task.stages" :key="s.id">
            <button v-if="!s.locked && (s.progress!==100 || s.localOwner)" class="button" @click="begin(task,'work',s.localOwner?'上报进度':s.owner?'确认接手':'领取阶段',s,s.localOwner)">
              {{s.localOwner?'上报':s.owner?'接手':'领取'}} · {{s.name}}
            </button>
          </template>
        </div>
        <div v-if="!archived&&task.status!=='completed'" class="center-actions">
          <select aria-label="当前活动" v-model="activity"><option value="implement">开发</option><option value="review">评审</option><option value="test">测试</option><option value="debug">排查</option></select>
          <button class="button" @click="checkHints(task)">查看检查建议</button><span>{{hint}}</span>
        </div>
        <ol v-if="records.length">
          <li v-for="record in records" :key="record.seq" :style="{ '--agent': brand(record.agent).color }" data-testid="task-report">
            <time :datetime="record.reportedAt" :title="new Date(record.reportedAt).toLocaleString()">{{ dateFormat.format(new Date(record.reportedAt)) }}</time>
            <div class="report-copy">
              <div class="report-label">
                <b>{{ record.stageName }}</b>
                <span class="report-actor" :title="record.agent + ' #' + record.assignmentId"><img v-if="brand(record.agent).icon" :src="brand(record.agent).icon" alt="" />{{ record.agent }}</span>
                <strong>{{ record.progress }}%</strong>
              </div>
              <p>{{ record.message }}</p>
            </div>
          </li>
        </ol>
        <p v-else class="empty-reports">{{ stage && !stage.owner ? stage.name + '尚未领取' : '暂无进度上报' }}</p>
        <details class="event-log" v-if="task.events.length"><summary>计划与验收历史 · {{task.events.length}}</summary>
          <details v-for="event in task.events" :key="event.seq">
           <summary>{{new Date(event.occurredAt).toLocaleString()}}　{{eventNames[event.kind]||event.kind}}　计划 {{event.planRevision}} / 修订 {{event.taskRevision}}</summary>
           <p>{{event.snapshot.title}} · {{event.snapshot.progress}}%　{{event.snapshot.detail?.reason||event.snapshot.detail?.message||''}} {{event.snapshot.detail?.issue}}</p>
           <p v-if="event.snapshot.detail?.to">{{event.snapshot.detail.from||'待领取'}} → {{event.snapshot.detail.to}} · #{{event.snapshot.detail.assignmentId}}</p>
           <p v-for="s in event.snapshot.stages" :key="s.id">{{s.name}} · 权重 {{Number(s.share.toFixed(2))}}% · 进度 {{s.progress}}% {{s.locked?'· 只读':''}}</p>
          </details>
        </details>
      </section>
    </article>
    <dialog ref="operation" class="modal glass-raised task-editor" @keydown.stop>
      <form v-if="op" @submit.prevent="confirmOperation">
       <h2>{{op.title}}</h2><b>{{op.task.title}} {{op.stage ? ' / '+op.stage.name:''}}</b>
       <p v-if="op.stage?.owner&&!op.report">当前由 {{op.stage.owner}} 负责（#{{op.stage.assignmentId}}）。接手后原凭据失效。</p>
       <p v-if="op.action==='accept'">验收后本代已完成阶段将锁定，重做须在新计划中进行。</p>
       <label v-if="op.report" class="field">完成比例（%）<input v-model.number="percent" type="number" min="0" max="100" required/></label>
       <label v-if="op.report||['rework','feedback'].includes(op.action)" class="field">说明<textarea v-model.trim="note" rows="3" required/></label>
       <label v-if="op.action==='rework'" class="field">同因返工时注明原遗漏或报告编号<input v-model.trim="issue" placeholder="新需求留空，提交后创建新的整改阶段"/></label>
       <p v-if="formError" role="alert">{{formError}}</p>
       <footer><button type="button" class="button" @click="operation?.close()">取消</button><button class="button primary" :disabled="saving">{{op.title}}</button></footer>
      </form>
    </dialog>
    <dialog ref="dialog" class="modal glass-raised task-editor" aria-labelledby="task-editor-title" @keydown.stop @cancel="saving && $event.preventDefault()">
      <form @submit.prevent="save">
        <div class="modal-heading">
          <h2 id="task-editor-title">{{ editing ? '编辑任务' : '新建任务' }}</h2>
          <button type="button" class="icon-button" aria-label="关闭" :disabled="saving" @click="dialog?.close()"><X :size="17" /></button>
        </div>
        <div v-if="recovered&&!preview" class="center-actions"><span>已恢复本机草稿</span><button type="button" class="button" @click="discardDraft">放弃草稿</button></div>
        <template v-if="preview">
        <h3>{{draft.title}} · 确认变更</h3>
        <p>{{draft.description}} · {{draft.needsReview?'人工验收':'自动完成'}}</p>
        <p v-for="(s,i) in summary" :key="i">{{s.name}} · 权重 {{Number(s.share.toFixed(2))}}% · {{s.prior?.locked?'沿用已锁定成果':s.prior?'保留进度 '+s.progress+'%':'新增，从 0% 领取'}}</p>
        <p>调整后总进度 {{Number(summary.reduce((v,s)=>v+s.share*s.progress/100,0).toFixed(2))}}%。只改名称保留决定。变更阶段、权重或要求将开启新计划，移除的阶段保留历史。</p>
        </template><template v-else>
        <label class="field">任务名称<input v-model.trim="draft.title" autofocus required placeholder="例如，开发登录功能" /></label>
        <label class="field">工作要求<textarea v-model="draft.description" rows="3" placeholder="可选" /></label>
        <div class="stage-editor-heading"><b>任务阶段</b>
          <button type="button" class="button" @click="draft.stages.push({ name: '', weight: null })"><Plus :size="14" />添加阶段</button>
        </div>
        <p class="editor-help">{{ draft.stages.length ? '权重留空时均分剩余比例，全部填写时合计为 100%。' : '未预设阶段时，由 AI 领取后划分。' }}</p>
        <div v-for="(s, index) in draft.stages" :key="s.id ?? index" class="stage-edit-row">
          <input v-model.trim="s.name" :aria-label="'阶段 ' + (index + 1)" required placeholder="阶段名称" />
          <input v-model.number="s.weight" type="number" step="any" min="0" max="100" :aria-label="'阶段 ' + (index + 1) + ' 权重'" placeholder="自动" />%
          <button type="button" class="icon-button" v-if="s.id" @click="draft.stages[index]={name:s.name,weight:s.weight}" title="重做此阶段，重新领取">重做</button>
          <button type="button" class="icon-button" :disabled="!index" aria-label="上移" @click="move(index, -1)"><ArrowUp :size="15" /></button>
          <button type="button" class="icon-button" :disabled="index === draft.stages.length - 1" aria-label="下移" @click="move(index, 1)"><ArrowDown :size="15" /></button>
          <button type="button" class="icon-button" aria-label="移除阶段" @click="draft.stages.splice(index, 1)"><X :size="15" /></button>
        </div>
        <label class="task-check"><input type="checkbox" v-model="draft.needsReview" />全部阶段完成后由我验收</label></template>
        <p role="alert" v-if="formError">{{ formError }}</p>
        <footer>
          <button type="button" class="button" :disabled="saving" @click="preview?preview=false:dialog?.close()">{{preview?'返回修改':'关闭并保留草稿'}}</button>
          <button class="button primary" :disabled="saving || !draft.title">{{ editing ? (preview?'确认保存':'预览修改') : '创建任务' }}</button>
        </footer>
      </form>
    </dialog>
  </section>
</template>

<style scoped>
.work-actions{display:flex;align-items:center;gap:10px;flex-wrap:wrap;padding:0 0 14px;font-size:12px;color:var(--muted)}
.work-actions span{margin-left:auto}.work-actions button{font-size:12px;overflow-wrap:anywhere;max-width:100%}
.event-log{padding:12px 0 16px;font-size:13px;color:var(--muted);line-height:1.9}
.event-log summary{cursor:pointer}.event-log details{padding-left:16px}.event-log p{padding-left:20px}
.stage-edit-row:has(>button:nth-of-type(4)){grid-template-columns:minmax(90px,1fr) 72px auto 40px 26px 26px 26px}

.task-panel { flex: 1; min-height: 0; overflow: auto; padding: 0 3px 28px; container-type: inline-size; }
.task-actions, .task-head, .task-strip, .task-details header, .report-label, .stage-editor-heading, .task-check {
  display: flex;
  align-items: center;
  gap: 10px;
}
.task-actions, .stage-editor-heading { justify-content: space-between; }
.task-actions { padding: 2px 4px 10px; font-weight: 600; }
.task-actions b { color: var(--muted); padding-left: 4px; font-variant-numeric: tabular-nums; }
.task-empty, .task-card { border-radius: var(--radius-panel); }
.task-empty { padding: 70px 10px; display: grid; justify-items: center; gap: 14px; color: var(--muted); }
.task-card { --pad: clamp(14px, 3cqi, 30px); margin-bottom: 14px; padding: 18px var(--pad) 0; }
.task-head { flex-wrap: wrap; gap: 7px; }
.task-head h2 { font-size: 17px; font-weight: 630; overflow-wrap: anywhere; }
.task-state { font-size: 12px; background: var(--soft); color: var(--accent-text); border-radius: 99px; padding: 4px 9px; }
.task-state.review { background: color-mix(in srgb, #dd9a35 19%, var(--bg)); color: color-mix(in srgb, #c17b15, var(--fg)); }
.task-state.completed { background: color-mix(in srgb, #268d75 16%, var(--bg)); color: color-mix(in srgb, #268d75, var(--fg)); }
.task-description, .report-copy p { white-space: pre-wrap; overflow-wrap: anywhere; line-height: 1.65; }
.task-description { margin-top: 7px; color: var(--muted); }
.task-total { display: flex; align-items: center; gap: 9px; margin-left: auto; color: var(--muted); font-size: 12px; }
.task-total strong { color: var(--fg); font-size: 23px; font-weight: 630; letter-spacing: -.04em; }
.task-strip { padding: 16px 0 19px; }
.task-planning { flex: 1; font-size: 13px; color: var(--muted); }
.task-fold[aria-expanded=true] svg { transform: rotate(180deg); }
.task-stages { flex: 1; min-width: 0; display: grid; align-items: center; }
.task-track, .stage-labels { grid-area: 1/1; display: grid; grid-template-columns: var(--columns); }
.task-track { position: relative; z-index: 1; border-radius: 999px; overflow: hidden; height: 14px; }
.task-block, .stage-label, .clear-filter { border: none; padding: 0; background: transparent; }
.task-block { min-width: 0; background: color-mix(in srgb, var(--agent) 23%, var(--bg)); }
.task-block.unclaimed { background: color-mix(in srgb, var(--faint) 25%, var(--bg)); }
.task-block span { display: block; height: 100%; background: var(--agent); }
.task-block:hover { filter: brightness(.9); }
.task-block:focus-visible { outline: none; filter: brightness(.75); }
.stage-label { min-width: 0; border-radius: 8px; display: grid; grid-template-rows: 22px 30px 22px; padding: 3px 9px; }
.stage-label:hover, .stage-label[aria-pressed=true] { background: color-mix(in srgb, var(--agent) 12%, transparent); }
.stage-title, .stage-owner, .report-actor { display: flex; gap: 6px; align-items: center; }
.stage-title, .stage-owner { min-width: 0; justify-content: center; }
.stage-title > span, .stage-owner > span { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.stage-title { font-weight: 550; }
.stage-title b, .report-label strong { font-variant-numeric: tabular-nums; color: color-mix(in srgb, var(--agent) var(--task-tint, 74%), var(--fg)); }
:global([data-color-scheme="dark"] .task-card) { --task-tint: 52%; }
.stage-owner, .report-actor { color: var(--muted); font-size: 12px; }
.stage-owner { grid-row: 3; }
.stage-owner i { width: 7px; height: 7px; border-radius: 50%; background: var(--agent); }
.stage-owner img, .report-actor img { width: 17px; height: 17px; object-fit: contain; }
.task-review { display: flex; justify-content: flex-end; margin-bottom: 14px; }
.task-details { border-top: 1px solid var(--line); padding-bottom: 10px; }
.task-details header { padding: 16px 0; }
.task-details h3 { font-size: 14px; flex-shrink: 0; }
.task-details header span, .empty-reports { font-size: 12px; color: var(--muted); overflow-wrap: anywhere; }
.clear-filter { margin-left: auto; color: var(--accent-text); font-size: 12px; flex-shrink: 0; }
.empty-reports { text-align: center; padding: 14px 0 22px; }
.task-details ol { list-style: none; padding: 0; }
.task-details li { display: grid; grid-template-columns: 98px 1fr; }
.task-details time { padding-top: 2px; font-size: 12px; line-height: 18px; font-variant-numeric: tabular-nums; color: var(--muted); }
.report-copy { padding: 0 0 18px 20px; min-width: 0; position: relative; }
.report-copy::before { content: ''; position: absolute; left: -4px; top: 7px; width: 9px; height: 9px; border-radius: 50%; background: var(--agent); }
.task-details li:not(:last-child) .report-copy::after { content: ''; position: absolute; width: 1px; background: var(--line); top: 18px; bottom: -5px; left: 0; }
.report-label { min-height: 22px; flex-wrap: wrap; overflow-wrap: anywhere; }
.report-label strong { margin-left: auto; }
.report-copy p { margin-top: 3px; color: var(--muted); }
.task-editor { margin: auto; color: inherit; width: min(520px, 94vw); }
.task-editor::backdrop { background: var(--scrim); }
.task-editor textarea, .stage-edit-row input { padding: 9px; border: 1px solid var(--line); border-radius: 10px; color: var(--fg); background: var(--bg); min-width: 0; width: 100%; resize: vertical; }
.task-editor .field, .stage-editor-heading, .task-check { margin-top: 16px; }
.editor-help { color: var(--muted); font-size: 12px; margin: 6px 0 10px; }
.stage-edit-row { display: grid; align-items: center; grid-template-columns: 1fr 72px auto repeat(3,32px); gap: 5px; margin: 6px 0; }
.task-panel [role=alert] { padding: 9px 0; color: color-mix(in srgb, #db4040 77%, var(--fg)); }
.compact .task-track { grid-area: 1/1; }
.compact .stage-labels { grid-area: 2/1; grid-template-columns: repeat(auto-fit,minmax(min(135px,100%),1fr)); margin-top: 8px; }
.compact .stage-label { grid-template-rows: 22px 2px 22px; }
@container (min-width: 485px) and (max-width: 750px) {
  .task-stages:not(.compact) .stage-label { padding-inline: 2px; grid-template-rows: 39px 30px 39px; }
  .task-stages:not(.compact) .stage-title { flex-direction: column; gap: 2px; align-self: end; font-size: 12px; }
  .task-stages:not(.compact) .stage-title > span { max-width: 100%; }
  .task-stages:not(.compact) .stage-owner { align-self: start; font-size: 11px; gap: 3px; }
}
@container (max-width: 484px) {
  .task-track { grid-area: 1/1; height: 17px; }
  .stage-labels { grid-area: 2/1; grid-template-columns: repeat(2,minmax(0,1fr)); margin-top: 8px; }
  .stage-label { grid-template-rows: 22px 2px 22px; padding-inline: 4px; }
  .stage-title { font-size: 12px; }
  .task-fold { align-self: flex-start; margin-top: -7px; }
}
@container (max-width: 490px) {
  .task-details li { grid-template-columns: 50px 1fr; }
  .report-copy { padding-left: 12px; }
  .task-details time { font-size: 11px; }
  .report-label { gap: 5px; }
}
</style>

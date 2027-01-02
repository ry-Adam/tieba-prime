<script lang="ts">
  import { SvelteSet } from 'svelte/reactivity';
  import { api, errorText } from '$lib/api';
  import { connection } from '$lib/stores/connection.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { AuthorBrief, CommentItem, PostItem, ThreadDetail } from '$lib/types';
  import { displayName, splitList } from '$lib/utils/format';
  import Avatar from '../ui/Avatar.svelte';
  import Badge from '../ui/Badge.svelte';
  import BanReasonField from '../ui/BanReasonField.svelte';
  import DaysPicker from '../ui/DaysPicker.svelte';
  import Field from '../ui/Field.svelte';
  import Modal from '../ui/Modal.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import State from '../ui/State.svelte';

  let { detail }: { detail: ThreadDetail } = $props();

  interface Speech {
    pid: number;
    floor: number;
    text: string;
    hasImage: boolean;
  }
  interface Person {
    author: AuthorBrief;
    speeches: Speech[];
    shield: string | null;
  }
  type Action = 'block' | 'delete' | 'both';

  // svelte-ignore state_referenced_locally
  let posts = $state<PostItem[]>(detail.posts);
  // svelte-ignore state_referenced_locally
  let pagesRead = new SvelteSet<number>([detail.page]);
  let reading = $state(false);
  let keywords = $state('');
  let maxLevel = $state<number | null>(null);
  let ip = $state('');
  let imageOnly = $state(false);
  let manual = $state<Record<string, boolean>>({});
  let action = $state<Action>('block');
  let days = $state(1);
  let reason = $state('');
  let busy = $state(false);
  let progress = $state<string | null>(null);

  const op = $derived(detail.thread.author.portrait);
  const close = () => (ui.sweeping = null);

  const people = $derived.by<Person[]>(() => {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local aggregation Map inside $derived.by
    const map = new Map<string, Person>();
    const add = (author: AuthorBrief, speech: Speech) => {
      if (!author.portrait || author.portrait === op) return;
      const person = map.get(author.portrait) ?? {
        author,
        speeches: [],
        shield: author.is_bawu ? '吧务保护' : data.noteOf(author)?.is_whitelisted ? '白名单' : null,
      };
      person.speeches.push(speech);
      map.set(author.portrait, person);
    };
    for (const post of posts) {
      add(post.author, { pid: post.pid, floor: post.floor, text: post.content, hasImage: post.images.length > 0 });
      for (const c of post.comments as CommentItem[]) add(c.author, { pid: c.cid, floor: post.floor, text: c.content, hasImage: false });
    }
    return [...map.values()];
  });

  const words = $derived(splitList(keywords.toLowerCase()));
  const places = $derived(splitList(ip));
  const filtering = $derived(words.length > 0 || places.length > 0 || maxLevel !== null || imageOnly);

  /** 命中条件的发言；人的条件不满足时为空 */
  function hits(person: Person): Speech[] {
    if (maxLevel !== null && person.author.level > maxLevel) return [];
    if (places.length && !places.some((p) => person.author.ip_location.includes(p))) return [];
    return person.speeches.filter(
      (s) => (!words.length || words.some((w) => s.text.toLowerCase().includes(w))) && (!imageOnly || s.hasImage),
    );
  }
  const matched = $derived(people.map((person) => ({ person, hits: hits(person) })).filter((m) => m.hits.length > 0));
  /** 设了条件时默认全选命中的人；没设条件时一个也不选，避免误伤 */
  const isPicked = (person: Person) => !person.shield && (manual[person.author.portrait] ?? filtering);
  const picked = $derived(matched.filter((m) => isPicked(m.person)));
  const selectable = $derived(matched.filter((m) => !m.person.shield));
  const speechCount = $derived(picked.reduce((sum, m) => sum + m.hits.length, 0));
  const verb = $derived(
    { block: `封禁 ${picked.length} 人`, delete: `删除 ${speechCount} 条发言`, both: `封禁 ${picked.length} 人并删除 ${speechCount} 条` }[action],
  );

  async function readAll() {
    reading = true;
    try {
      for (let page = 1; page <= detail.total_pages; page++) {
        if (pagesRead.has(page)) continue;
        const result = await api.thread(detail.thread.tid, { fid: detail.thread.fid, page, lzOnly: false });
        const known = new Set(posts.map((p) => p.pid));
        posts = [...posts, ...result.posts.filter((p) => !known.has(p.pid))];
        pagesRead.add(page);
      }
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      reading = false;
    }
  }

  async function submit() {
    if (busy || reading || !picked.length) return;
    busy = true;
    // 从这里起只认按下按钮那一刻的名单和选项，等待期间界面怎么变都不影响要处置的对象
    const { fid, tid } = detail.thread;
    const plan = {
      action,
      days,
      reason: reason.trim(),
      people: picked.map(({ person }) => ({ portrait: person.author.portrait, name: displayName(person.author) })),
      targets: picked.flatMap((m) => m.hits.map((h) => ({ pid: h.pid, portrait: m.person.author.portrait }))),
    };
    const session = connection.generation;
    try {
      if (plan.action !== 'delete') {
        progress = '正在提交封禁…';
        const job = await api.createBatch({
          account_id: null,
          fid,
          day: plan.days,
          reason: plan.reason,
          items: plan.people.map(({ portrait, name }) => ({
            id: portrait,
            raw_input: portrait,
            portrait,
            nick_name: name,
            status: 'pending',
            error: null,
          })),
        });
        if (session !== connection.generation) return;
        data.jobs.value = [job, ...data.jobs.value.filter((j) => j.id !== job.id)];
      }
      let failed = 0;
      if (plan.action !== 'block') {
        for (const [i, item] of plan.targets.entries()) {
          // 中途退出或换了服务器就停手，剩下的不能发到新的服务上
          if (session !== connection.generation) return;
          progress = `正在删除 ${i + 1} / ${plan.targets.length}`;
          await api
            .deleteContent({
              account_id: null,
              fid,
              tid,
              pid: item.pid,
              cascade_thread: false,
              also_block_days: null,
              target_portrait: item.portrait,
              reason: plan.reason || null,
            })
            .catch(() => (failed += 1));
        }
      }
      if (session !== connection.generation) return;
      close();
      const banned = plan.action !== 'delete';
      ui.toast(
        failed ? `有 ${failed} 条发言没有删掉` : banned ? '封禁已提交，正在排队处理' : '发言已删除',
        failed ? 'danger' : 'success',
        banned
          ? {
              label: '看进度',
              run: () => {
                workspace.batchSection = 'batch';
                workspace.openPage('batch');
              },
            }
          : undefined,
      );
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      busy = false;
      progress = null;
    }
  }
</script>

<Modal title="清理水贴" width={760} locked={busy} onclose={close}>
  <p class="text-sm text-ink-3">在「{detail.thread.title}」里按条件挑出人，一次封禁或删除 TA 们的回复，不会删除主题帖。</p>
  <fieldset class="min-w-0" disabled={busy || reading}>
  <div class="mt-4 grid gap-x-3 gap-y-3 md:grid-cols-[1fr_150px_110px]">
    <Field label="发言包含"><input class="field" bind:value={keywords} placeholder="多个词用逗号隔开，命中任意一个" /></Field>
    <Field label="IP 属地"><input class="field" bind:value={ip} placeholder="不限" /></Field>
    <Field label="等级不高于"><input class="field" type="number" min="1" max="18" bind:value={maxLevel} placeholder="不限" /></Field>
  </div>
  <div class="mt-3 flex flex-wrap items-center gap-x-5 gap-y-2 text-sm">
    <label class="flex min-h-9 items-center gap-2"><input type="checkbox" bind:checked={imageOnly} />只看带图的楼层</label>
    <span class="ml-auto text-ink-3 tabular-nums">已读 {pagesRead.size} / {Math.max(1, detail.total_pages)} 页，{people.length} 人</span>
    {#if pagesRead.size < detail.total_pages}
      <button class="btn" disabled={reading} onclick={readAll}>{reading ? '正在读取…' : '读取全部页'}</button>
    {/if}
  </div>

  <div class="mt-3 overflow-hidden rounded-xl border border-line">
    <label class="flex items-center gap-3 border-b border-line bg-sunken px-3.5 py-2 text-sm">
      <input
        type="checkbox"
        disabled={!selectable.length}
        checked={selectable.length > 0 && picked.length === selectable.length}
        indeterminate={picked.length > 0 && picked.length < selectable.length}
        onchange={(e) => {
          const on = e.currentTarget.checked;
          manual = { ...manual, ...Object.fromEntries(selectable.map((m) => [m.person.author.portrait, on])) };
        }}
      />
      {filtering ? `${matched.length} 人符合条件` : `全部 ${matched.length} 人`}<span class="ml-auto text-ink-3">已选 {picked.length} 人</span>
    </label>
    <ul class="scroll-y max-h-[34dvh] min-h-40">
      {#each matched as { person, hits: found } (person.author.portrait)}
        <li class="border-b border-line last:border-0">
          <label class="flex items-center gap-3 px-3.5 py-2 {person.shield ? 'opacity-60' : 'hover:bg-hover'}">
            <input
              type="checkbox"
              disabled={!!person.shield}
              checked={isPicked(person)}
              onchange={(e) => (manual = { ...manual, [person.author.portrait]: e.currentTarget.checked })}
            />
            <Avatar src={person.author.avatar_url} name={displayName(person.author)} size={26} />
            <span class="min-w-0 flex-1">
              <span class="flex items-center gap-1.5 text-sm">
                <span class="truncate">{displayName(person.author)}</span>
                <span class="shrink-0 text-xs text-ink-3">{person.author.level} 级 {person.author.ip_location}</span>
                {#if person.shield}<Badge tone="warn">{person.shield}</Badge>{/if}
              </span>
              <span class="block truncate text-xs text-ink-3">{found[0].floor} 楼：{found[0].text || '［图片］'}{found.length > 1 ? `（共 ${found.length} 条）` : ''}</span>
            </span>
          </label>
        </li>
      {:else}<li><State compact text="没有人符合这些条件" /></li>{/each}
    </ul>
  </div>

  <div class="mt-4 flex flex-col gap-3">
    <Segmented
      bind:value={action}
      label="处置方式"
      options={[{ value: 'block', label: '只封禁' }, { value: 'delete', label: '只删发言' }, { value: 'both', label: '封禁并删发言' }]}
    />
    {#if action !== 'delete'}
      <DaysPicker bind:value={days} />
      <BanReasonField bind:value={reason} compact testId="sweep-ban-reason" />
    {/if}
  </div>
  </fieldset>
  {#snippet footer()}
    {#if progress}<span class="mr-auto text-sm text-ink-2 tabular-nums" role="status">{progress}</span>{/if}
    <button class="btn" disabled={busy} onclick={close}>取消</button>
    <button class="btn btn-danger" disabled={busy || reading || !picked.length} onclick={submit}>{reading ? '正在读取其他页…' : picked.length ? verb : '先选择要处置的人'}</button>
  {/snippet}
</Modal>

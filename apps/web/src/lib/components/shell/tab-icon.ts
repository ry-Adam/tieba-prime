import FileText from 'lucide-svelte/icons/file-text';
import Flame from 'lucide-svelte/icons/flame';
import Globe from 'lucide-svelte/icons/globe';
import Hash from 'lucide-svelte/icons/hash';
import MessagesSquare from 'lucide-svelte/icons/messages-square';
import type { Tab } from '$lib/stores/workspace.svelte';
import { NAV } from './nav';

export function tabIcon(tab: Tab) {
  if (tab.kind === 'page') return NAV.find((n) => n.key === tab.page)?.icon ?? FileText;
  return { home: MessagesSquare, forum: Hash, thread: FileText, topic: Flame, web: Globe }[tab.kind];
}

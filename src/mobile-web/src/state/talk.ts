// A conversation with an agent: one of a task, or a chat. Both take the same calls.

import type { AgentPlace } from '../api/types/AgentPlace';

export type Talk = { task: string; place: AgentPlace } | { chat: string };

const enc = encodeURIComponent;

export function talkPath(talk: Talk): string {
  return 'chat' in talk ? `/api/chats/${enc(talk.chat)}` : `/api/tasks/${enc(talk.task)}/agents/${enc(talk.place.execution)}/${enc(talk.place.agent)}`;
}

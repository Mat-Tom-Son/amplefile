export interface ChatQueueState {
  revision: number;
  queued: { content: string; held?: boolean } | null;
}

/** A local edit is based on what was shown, or on the preceding edit's acknowledgement. */
export class QueuedMessageSync {
  private server: ChatQueueState = { revision: 0, queued: null };
  private pending?: { content: string | null; result: Promise<ChatQueueState> };
  local: string | null = null;

  get content() { return this.pending ? this.pending.content : this.local ?? this.server.queued?.content ?? null; }
  get held() { return !this.pending && this.server.queued?.held === true; }

  observe(state: ChatQueueState, snapshot = false) {
    if (snapshot || state.revision >= this.server.revision) this.server = state;
  }

  async edit(content: string | null, write: (expectedRevision: number) => Promise<ChatQueueState>) {
    const previous = this.pending;
    const revision = this.server.revision;
    const result = previous ? previous.result.then(state => write(state.revision)) : write(revision);
    const pending = { content, result };
    this.pending = pending;
    try {
      const state = await result;
      this.observe(content === null ? { ...state, queued: null } : state);
      return state;
    } finally {
      if (this.pending === pending) this.pending = undefined;
    }
  }
}

interface Line {
  chain: Promise<unknown>;
  blocked: boolean;
}

export class EditQueue {
  private lines = new Map<string, Line>();

  private line(id: string): Line {
    let l = this.lines.get(id);
    if (!l) this.lines.set(id, (l = { chain: Promise.resolve(), blocked: false }));
    return l;
  }

  isBlocked(id: string): boolean {
    return this.lines.get(id)?.blocked ?? false;
  }

  run<T>(id: string, task: () => Promise<T>): Promise<T | undefined> {
    const l = this.line(id);
    if (l.blocked) return Promise.resolve(undefined);
    const run = l.chain.then(task);
    l.chain = run.catch(() => {});
    return run;
  }

  drain(id: string): Promise<void> {
    return (this.lines.get(id)?.chain ?? Promise.resolve()).then(() => {});
  }

  block(id: string): void {
    this.line(id).blocked = true;
  }

  unblock(id: string): void {
    const l = this.lines.get(id);
    if (l) l.blocked = false;
  }

  async exclusive<T>(id: string, action: () => Promise<T>): Promise<T> {
    this.block(id);
    try {
      await this.drain(id);
      return await action();
    } finally {
      this.unblock(id);
    }
  }
}

export const editQueue = new EditQueue();

import type { Client } from '../bridge/client';

export class SearchChoices {
  #opening?: object;
  data = $state.raw<Awaited<ReturnType<Client['searchChoices']>>>();
  failed = $state(false);

  get opened() {
    return this.#opening !== undefined;
  }

  async open(read: Client['searchChoices'], isCurrent: () => boolean) {
    if (this.opened || !isCurrent()) return;
    const opening = {};
    this.#opening = opening;
    try {
      const data = await read();
      if (this.#opening === opening && isCurrent()) this.data = data;
    } catch {
      if (this.#opening === opening && isCurrent()) this.failed = true;
    }
  }

  clear() {
    this.#opening = undefined;
    this.data = undefined;
    this.failed = false;
  }
}

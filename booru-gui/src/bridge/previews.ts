import type { Card } from './types';

// A decoded image can outlive a protocol request. Clear the DOM on revocation,
// including recycled elements and nodes that are still loading.
export class PreviewBindings {
  private sources = new Map<string, string>();
  private bindings = new Map<HTMLImageElement, string>();

  bind(image: HTMLImageElement, selection: string) {
    this.bindings.set(image, selection);
    this.apply(image, selection);
    return () => {
      if (this.bindings.get(image) === selection) {
        this.bindings.delete(image);
        image.removeAttribute('src');
      }
    };
  }

  update(cards: Card[]) {
    this.sources.clear();
    for (const card of cards) {
      if (card.state.status === 'ready') this.sources.set(card.selection, card.state.uri);
    }
    for (const [image, key] of this.bindings) this.apply(image, key);
  }

  retain(visible: Set<string>) {
    for (const key of this.sources.keys()) if (!visible.has(key)) this.sources.delete(key);
    for (const [image, key] of this.bindings) if (!visible.has(key)) image.removeAttribute('src');
  }

  private apply(image: HTMLImageElement, key: string) {
    const uri = this.sources.get(key);
    if (!uri) image.removeAttribute('src');
    else if (image.getAttribute('src') !== uri) image.setAttribute('src', uri);
  }
}

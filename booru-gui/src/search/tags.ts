import type { Rating, Ratings, Site } from '../bridge/types';

export function token(value: string, caret: number) {
  const prefix = value.slice(0, caret).match(/\S*$/u)?.[0] ?? '';
  const tail = value.slice(caret).match(/^\S*/u)?.[0] ?? '';
  return { prefix, start: caret - prefix.length, end: caret + tail.length };
}

export function complete(
  value: string,
  caret: number,
  tag: string,
  expectedPrefix: string,
  selectionEnd: number,
) {
  const { start, end, prefix } = token(value, caret);
  if (caret !== selectionEnd || !prefix || prefix !== expectedPrefix) return;
  const before = value.slice(0, start) + tag;
  const after = value.slice(end) || ' ';
  return { value: before + after, caret: before.length + 1 };
}

export function splitTags(value: string) {
  return value.split(/\s+/u).filter(Boolean);
}

export function available(site: Site): Rating[] {
  return site !== 'yande.re'
    ? ['general', 'sensitive', 'questionable', 'explicit']
    : ['safe', 'questionable', 'explicit'];
}

export function selected(ratings: Ratings): readonly Rating[] {
  return ratings === 'default' ? ['safe', 'general'] : ratings;
}

export function toggle(ratings: Ratings, rating: Rating): Ratings {
  const values = selected(ratings);
  return values.includes(rating) ? values.filter((r) => r !== rating) : [...values, rating];
}

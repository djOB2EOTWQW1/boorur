import { invoke } from '@tauri-apps/api/core';

export function isDefaultSelection(value: unknown): boolean {
  const expected = [true, true, false, false, false];
  return (
    Array.isArray(value) &&
    value.length === expected.length &&
    expected.every((allowed, index) => value[index] === allowed)
  );
}

export async function checkPackagedCore(): Promise<boolean> {
  return isDefaultSelection(await invoke<unknown>('packaging_ratings'));
}

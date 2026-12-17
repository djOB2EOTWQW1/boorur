import { convertFileSrc, invoke } from '@tauri-apps/api/core';

export type Preview = { source: string; width: number };
export const settings = () => invoke<{ run: string; bytes: number }>('settings');
export const view = (action: string) => invoke('view', { action });
export const report = (data: object, done = false) => invoke('report', { data, done });

export async function prepare() {
  const items = await invoke<Preview[]>('prepare');
  return items.map(({ source, width }) => ({
    source:
      import.meta.env.MODE === 'assets'
        ? convertFileSrc(source)
        : 'booru-preview://localhost/' + source,
    width,
  }));
}

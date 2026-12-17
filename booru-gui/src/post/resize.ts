export const minPanel = 260;
export const maxPanel = (space: number) => Math.max(minPanel, space - 224);
export function panelWidth(wanted: number, space: number) {
  return Math.round(Math.min(maxPanel(space), Math.max(minPanel, wanted)));
}

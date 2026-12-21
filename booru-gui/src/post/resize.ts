export const minPanel = 260;
export const maxPanel = (space: number) => Math.max(minPanel, space - 224);
export function panelWidth(wanted: number, space: number) {
  return Math.round(Math.min(maxPanel(space), Math.max(minPanel, wanted || space * 0.4)));
}
export function artHeight(wanted: number | null, available: number) {
  return Math.round(Math.max(60, Math.min(available - 80, wanted ?? available * 0.6)));
}

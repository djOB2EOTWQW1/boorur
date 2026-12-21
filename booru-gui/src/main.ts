import { mount } from 'svelte';
import './styles/tokens.css';
import './styles/base.css';

const target = document.getElementById('app')!;
if (import.meta.env.MODE === 'media-probe') {
  void import('./bench/MediaProbe.svelte').then(({ default: Probe }) => mount(Probe, { target }));
} else if (import.meta.env.MODE === 'assets' || import.meta.env.MODE === 'memory') {
  void import('./bench/Bench.svelte').then(({ default: Bench }) => mount(Bench, { target }));
} else {
  void Promise.all([
    import('./App.svelte'),
    import.meta.env.MODE === 'packaging' ? undefined : import('./styles/font.css'),
  ]).then(([{ default: App }]) => mount(App, { target }));
}

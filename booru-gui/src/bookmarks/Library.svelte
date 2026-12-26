<script lang="ts">
  import type { Client } from '../bridge/client';
  import type { LibraryPage } from '../bridge/types';
  import { t } from '../text/catalog';
  import { describe } from '../text/search';
  import { flatTree } from './library';
  let {
    api,
    query,
    revision,
    rules,
  }: { api: Client; query: string; revision: string; rules: boolean } = $props();
  let page = $state.raw<LibraryPage>();
  let view = $state('all'),
    recent = $state(true),
    error = $state('');
  let refresh = $state(0);
  $effect(() => {
    void revision;
    void refresh;
    let current = true;
    page = undefined;
    error = '';
    api.bookmarks({ op: 'bookmark_list', view, query, recent, offset: 0 }).then(
      (result) => {
        if (current) page = result;
      },
      (e) => {
        if (current) error = describe(e);
      },
    );
    return () => {
      current = false;
    };
  });
</script>

<div class="library">
  {#if page}
    <aside>
      <button onclick={() => (view = 'all')}>{t('bmAll')} · {page.all}</button>
      <button onclick={() => (view = 'unsorted')}>{t('bmEmpty')} · {page.unsorted}</button>
      {#each flatTree(page.folders) as folder}<button onclick={() => (view = folder.id)}>
          {folder.path} · {folder.count}
        </button>{/each}
    </aside>
    <section>
      {#if rules}{#each page.rules as r}<p>
            {r.tag} · {page.folders.find((f) => f.id === r.id)?.name}
          </p>{/each}{/if}
      {#each page.posts as post}<p>{post.key} · {post.tags.join(' ')}</p>{:else}{t(
          'bmNoPosts',
        )}{/each}
    </section>
  {:else if error}<span role="alert">
      {error}<button onclick={() => refresh++}>{t('settings.retry')}</button>
    </span>{:else}{t('settings.loading')}{/if}
</div>

<style>
  .library {
    display: grid;
    grid-template-columns: 16rem minmax(0, 1fr);
    grid-area: 2/1;
    min-height: 0;
  }
  aside,
  section {
    overflow: auto;
    padding: 1rem;
  }
  aside {
    background: var(--surface);
    display: flex;
    flex-direction: column;
  }
</style>

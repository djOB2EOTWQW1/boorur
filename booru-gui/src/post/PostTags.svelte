<script lang="ts">
  import { t } from '../text/catalog';
  import { groupTags } from './groups';
  import type { TagInfo } from '../bridge/types';
  let {
    tags,
    tagClick,
    wrap,
  }: { tags: TagInfo[]; tagClick?: (tag: string, e: MouseEvent) => void; wrap: boolean } = $props();
</script>

<div class="post-tags">
  {#each groupTags(tags) as [category, names]}
    <h4 data-tag-category={category}>{t(category)} · {names.length}</h4>
    <ul class:wrap>
      {#each names as tag}<li>
          {#if tagClick}
            <button
              onclick={(e) => tagClick?.(tag, e)}
              oncontextmenu={(e) => {
                e.preventDefault();
                tagClick?.(tag, e);
              }}
            >
              <span data-tag-category={category}>{tag}</span>
            </button>
          {:else}<span data-tag-category={category}>{tag}</span>{/if}
        </li>{/each}
    </ul>
  {/each}
</div>

<style>
  h4 {
    margin: 0.65rem 0 0.25rem;
    font-size: var(--text-sm);
  }
  ul {
    list-style: none;
    padding: 0;
    margin: 0;
  }
  .wrap {
    display: flex;
    flex-wrap: wrap;
    gap: 0 0.7rem;
  }
  .post-tags li button {
    min-height: 0;
    border: 0;
    text-align: left;
    background: none;
    padding: 3px 0;
    overflow-wrap: anywhere;
  }
  .post-tags li button:hover {
    text-decoration: underline;
  }
</style>

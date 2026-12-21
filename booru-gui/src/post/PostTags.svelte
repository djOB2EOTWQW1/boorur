<script lang="ts">
  import { labels } from '../text/downloads';
  let {
    tags,
    tagClick,
  }: { tags: import('../bridge/types').TagInfo[]; tagClick: (tag: string, e: MouseEvent) => void } =
    $props();
</script>

<div class="post-tags">
  <strong>{labels.tags} · {tags.length}</strong>
  <ul>
    {#each tags as { name: tag }}<li>
        <button onclick={(e) => tagClick(tag, e)}>{tag}</button>
      </li>{:else}<li>
        {labels.missing}
      </li>{/each}
  </ul>
</div>

<style>
  .post-tags {
    border-top: 1px solid var(--border);
    padding-top: 10px;
    display: grid;
    grid-template-rows: auto minmax(0, 1fr);
    gap: 10px;
    min-height: 0;
  }
  ul {
    display: flex;
    flex-wrap: wrap;
    align-content: flex-start;
    gap: 6px;
    list-style: none;
    padding: 0;
    margin: 0;
    overflow: auto;
  }
  .post-tags li button {
    min-height: 0;
    border: 0;
    font: inherit;
    background: var(--surface-active);
    padding: 3px 8px;
    border-radius: 4px;
    color: var(--tag-unclassified);
    overflow-wrap: anywhere;
    font-size: var(--text-sm);
  }
</style>

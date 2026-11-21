<script lang="ts">
  import { untrack } from 'svelte';
  import MetadataFieldsEditor from './MetadataFieldsEditor.svelte';
  import { changedMetadata, createMetadataDraft } from '$lib/services/metadata-fields';
  import type { MetadataEdits, MetadataProposal as Proposal } from '$lib/types/metadata-ai';

  let {
    proposal,
    replace,
    busy,
    onapply,
    ondismiss,
    onreextract,
  }: {
    proposal: Proposal;
    replace: boolean;
    busy: boolean;
    onapply: (edits: MetadataEdits) => void;
    ondismiss: () => void;
    onreextract: () => void;
  } = $props();
  let draft = $state(untrack(() => createMetadataDraft(proposal.fields)));
</script>

<form
  class="space-y-3"
  onsubmit={(event) => {
    event.preventDefault();
    if (!busy) onapply(changedMetadata(draft, proposal.fields));
  }}
>
  <fieldset disabled={busy} class="min-w-0">
    <MetadataFieldsEditor bind:draft />
  </fieldset>
  <p class="text-zinc-400">
    {replace
      ? 'Applying can replace previous edits to titles, artists, and context when a suggestion is available.'
      : 'Applying keeps previous manual edits unless you edit those fields here.'}
    Fields you change here are saved as manual edits.
  </p>
  <div class="flex flex-wrap gap-2">
    <button class="button-primary" disabled={busy}> Apply suggestion </button>
    <button class="button-secondary" type="button" disabled={busy} onclick={ondismiss}>
      Dismiss suggestion
    </button>
    <button class="button-secondary" type="button" disabled={busy} onclick={onreextract}>
      Extract again
    </button>
  </div>
</form>

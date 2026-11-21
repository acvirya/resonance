<script lang="ts">
  import { untrack } from 'svelte';
  import MetadataFieldsEditor from './MetadataFieldsEditor.svelte';
  import MetadataProposal from './MetadataProposal.svelte';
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
  let recordingMatched = $derived(proposal.recording?.matched ?? !proposal.uncertain);
</script>

<form
  class="space-y-3"
  onsubmit={(event) => {
    event.preventDefault();
    if (!busy) onapply(changedMetadata(draft, proposal.fields));
  }}
>
  {#if !proposal.videoOnly}
    <p class={recordingMatched ? 'text-emerald-300' : 'text-amber-300'}>
      {recordingMatched
        ? 'Recording matched'
        : 'Recording match uncertain. Check the sources for this version.'}
    </p>
    {#if !proposal.recordingValidated}
      <p class="text-amber-300">
        This suggestion used older recording checks. Extract again to refresh the evidence.
      </p>
    {/if}
  {/if}
  <fieldset disabled={busy} class="min-w-0">
    <MetadataFieldsEditor bind:draft {proposal} />
  </fieldset>
  <p class="text-zinc-400">
    {replace && proposal.videoOnly
      ? 'Applying can replace previous edits to titles, artists, and context when a suggestion is available.'
      : replace
        ? 'Applying replaces previous manual edits. Empty suggestions use saved YouTube metadata where available.'
        : 'Applying keeps previous manual edits unless you edit those fields here.'}
    Fields you change here are saved as manual edits.
  </p>
  <div class="flex flex-wrap gap-2">
    <button class="button-primary" disabled={busy}>
      {replace && !proposal.videoOnly ? 'Replace all edits' : 'Apply suggestion'}
    </button>
    <button class="button-secondary" type="button" disabled={busy} onclick={ondismiss}>
      Dismiss suggestion
    </button>
    <button class="button-secondary" type="button" disabled={busy} onclick={onreextract}>
      Extract again
    </button>
  </div>
</form>
<MetadataProposal {proposal} showFields={false} />

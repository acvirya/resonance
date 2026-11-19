<script lang="ts">
  import { onMount } from 'svelte';
  import { metadataAi, metadataPrice, reasoningOptions } from '$lib/services/metadata-ai';
  import { toasts } from '$lib/stores/toasts.svelte';
  import type { MetadataConfiguration, MetadataModel } from '$lib/types/metadata-ai';
  import SelectField from './SelectField.svelte';

  let {
    configuration,
    onsaved,
  }: {
    configuration: MetadataConfiguration;
    onsaved: () => void;
  } = $props();
  let draft = $state<MetadataConfiguration>();
  let models = $state<MetadataModel[]>([]);
  let loading = $state(false);
  let saving = $state(false);
  let selection = $derived(draft ?? configuration);
  let selected = $derived(models.find((item) => item.id === selection.model));
  let provider = $derived(selected?.providers.find((item) => item.id === selection.provider));
  let efforts = $derived(
    reasoningOptions(selection.model, selection.provider, !!provider?.supportsReasoning),
  );

  async function loadModels() {
    loading = true;
    try {
      models = await metadataAi.models();
    } catch (error) {
      toasts.show(error);
    } finally {
      loading = false;
    }
  }
  onMount(() => void loadModels());

  function chooseModel(id: string) {
    const model = models.find((item) => item.id === id);
    const next = model?.providers[0];
    if (next) draft = { ...selection, model: id, provider: next.id, reasoning: 'default' };
  }
  async function save() {
    saving = true;
    try {
      await metadataAi.setModel(selection);
      onsaved();
      toasts.show('Model settings saved', 'info');
    } catch (error) {
      toasts.show(error);
    } finally {
      saving = false;
    }
  }
</script>

<section class="panel space-y-3" aria-label="Extraction model">
  {#if models.length}
    <div class="grid min-w-0 gap-3 sm:grid-cols-3">
      <div class="grid min-w-0 gap-1.5">
        <span class="text-xs text-zinc-400">Model</span>
        <SelectField
          value={selection.model}
          label="Model"
          options={models.map((item) => ({ value: item.id, label: item.name }))}
          onchange={chooseModel}
        />
      </div>
      <div class="grid min-w-0 gap-1.5">
        <span class="text-xs text-zinc-400">Provider</span>
        <SelectField
          value={selection.provider}
          label="Provider"
          options={selected?.providers.map((item) => ({ value: item.id, label: item.name })) ?? []}
          onchange={(value) => (draft = { ...selection, provider: value, reasoning: 'default' })}
        />
      </div>
      <div class="grid min-w-0 gap-1.5">
        <span class="text-xs text-zinc-400">Reasoning effort</span>
        <SelectField
          value={selection.reasoning}
          label="Reasoning effort"
          options={efforts}
          onchange={(value) => (draft = { ...selection, reasoning: value })}
        />
      </div>
    </div>
  {/if}
  <div class="flex flex-wrap items-center justify-between gap-3">
    <div class="min-w-0 text-xs text-zinc-400">
      <p>USD per 1M tokens</p>
      <dl class="mt-1 flex flex-wrap gap-x-4 gap-y-1 tabular-nums">
        {#each [['Input', provider?.promptPrice], ['Output', provider?.completionPrice], ['Cache read', provider?.cacheReadPrice], ['Cache write', provider?.cacheWritePrice]] as [label, price] (label)}
          <div class="flex gap-1">
            <dt>{label}</dt>
            <dd class="text-zinc-200">{metadataPrice(price as number | null | undefined)}</dd>
          </div>
        {/each}
      </dl>
    </div>
    <div class="flex flex-wrap gap-2">
      <button class="button-secondary" disabled={loading} onclick={() => void loadModels()}>
        {loading ? 'Loading prices…' : 'Refresh prices'}
      </button>
      <button
        class="button-primary"
        disabled={!draft ||
          !provider ||
          saving ||
          (draft.model === configuration.model &&
            draft.provider === configuration.provider &&
            draft.reasoning === configuration.reasoning)}
        onclick={() => void save()}
      >
        Save model
      </button>
    </div>
  </div>
</section>

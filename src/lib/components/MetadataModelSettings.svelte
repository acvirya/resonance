<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { metadataAi, metadataPrice, reasoningOptions } from '$lib/services/metadata-ai';
  import type { MetadataConfiguration, MetadataModel, MetadataRoute } from '$lib/types/metadata-ai';
  import SearchField from './SearchField.svelte';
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
  let routes = $state<{ model: string; items: MetadataRoute[] }>();
  let modelError = $state('');
  let routeError = $state('');
  let modelsLoading = $state(false);
  let routesLoading = $state(false);
  let refreshRoutes = $state(0);
  let appliedRefresh = 0;
  let saving = $state(false);
  let saveError = $state('');
  let saveRequest = 0;
  let choosing = $state(false);
  let modelSearch = $state('');
  let visibleModels = $state(20);
  let modelChooser = $state<HTMLButtonElement>();
  let chooser = $state<HTMLElement>();
  let selection = $derived(draft ?? configuration);
  let selected = $derived(models.find((item) => item.id === selection.model));
  let modelRoutes = $derived(routes?.model === selection.model ? routes.items : []);
  let route = $derived(modelRoutes.find((item) => item.id === selection.provider));
  let normalEfforts = $derived(route ? reasoningOptions(route.reasoning) : []);
  let efforts = $derived(
    route?.reasoning.maxBudget
      ? [...normalEfforts, { value: 'budget', label: 'Token budget' }]
      : normalEfforts,
  );
  let budgetMode = $derived(selection.reasoning.startsWith('budget:'));
  let tokens = $derived(budgetMode ? Number(selection.reasoning.slice(7)) : undefined);
  let validEffort = $derived(
    budgetMode
      ? Number.isInteger(tokens) && tokens! >= 1024 && tokens! <= (route?.reasoning.maxBudget ?? 0)
      : efforts.some(({ value }) => value === selection.reasoning),
  );
  let matches = $derived.by(() => {
    const terms = modelSearch.trim().toLowerCase().split(/\s+/);
    return models.filter(({ name, id }) =>
      terms.every((term) => `${name} ${id}`.toLowerCase().includes(term)),
    );
  });

  async function loadModels(refresh = false) {
    modelsLoading = true;
    modelError = '';
    try {
      models = await metadataAi.models(refresh);
      if (refresh) refreshRoutes++;
    } catch (error) {
      modelError = String(error);
    } finally {
      modelsLoading = false;
    }
  }
  onMount(() => void loadModels());

  $effect(() => {
    const model = selected?.id;
    const refresh = refreshRoutes !== appliedRefresh;
    appliedRefresh = refreshRoutes;
    let active = true;
    routeError = '';
    routesLoading = !!model;
    if (model) {
      void metadataAi
        .routes(model, refresh)
        .then((items) => {
          if (active) routes = { model, items };
        })
        .catch((error) => {
          if (active) routeError = String(error);
        })
        .finally(() => {
          if (active) routesLoading = false;
        });
    }
    return () => {
      active = false;
    };
  });

  $effect(() => {
    const container = chooser;
    if (!container) return;
    function handleEscape(event: KeyboardEvent) {
      if (event.key !== 'Escape') return;
      event.stopPropagation();
      choosing = false;
      modelChooser?.focus();
    }
    container.addEventListener('keydown', handleEscape);
    return () => container.removeEventListener('keydown', handleEscape);
  });

  async function toggleChooser() {
    choosing = !choosing;
    if (choosing) {
      modelSearch = '';
      visibleModels = 20;
      await tick();
      chooser?.querySelector('input')?.focus();
    }
  }

  function chooseModel(id: string) {
    if (selection.model !== id)
      void save({ ...selection, model: id, provider: '', reasoning: 'default' });
    choosing = false;
    modelChooser?.focus();
  }

  async function save(next: MetadataConfiguration) {
    const request = ++saveRequest;
    draft = next;
    saving = true;
    saveError = '';
    try {
      await metadataAi.setModel(next);
      if (request === saveRequest) onsaved();
    } catch (error) {
      if (request === saveRequest) saveError = String(error);
    } finally {
      if (request === saveRequest) saving = false;
    }
  }
</script>

<section class="panel space-y-3" aria-label="Extraction model">
  <div class="grid min-w-0 gap-3 lg:grid-cols-3">
    <div class="grid min-w-0 content-start gap-1.5">
      <span class="text-xs text-zinc-400">Model</span>
      <button
        type="button"
        bind:this={modelChooser}
        class="field min-w-0 text-left text-sm hover:border-zinc-500"
        aria-label="Choose OpenRouter model"
        aria-expanded={choosing}
        disabled={!models.length}
        onclick={() => void toggleChooser()}
        ><span class="block truncate" title={selection.model}
          >{selected?.name ?? selection.model}</span
        ></button
      >
    </div>
    {#if modelRoutes.length}
      <div class="grid min-w-0 content-start gap-1.5">
        <span class="text-xs text-zinc-400">Provider</span>
        <SelectField
          value={selection.provider}
          label="Provider"
          options={modelRoutes.map((item) => ({ value: item.id, label: item.name }))}
          onchange={(value) => {
            if (value !== selection.provider)
              void save({ ...selection, provider: value, reasoning: 'default' });
          }}
        />
      </div>
    {/if}
    {#if route && (efforts.length > 1 || !validEffort)}
      <div class="grid min-w-0 content-start gap-1.5">
        <span class="text-xs text-zinc-400">Reasoning effort</span>
        <SelectField
          value={budgetMode ? 'budget' : selection.reasoning}
          label="Reasoning effort"
          options={efforts}
          onchange={(value) =>
            void save({
              ...selection,
              reasoning:
                value === 'budget'
                  ? `budget:${Math.min(2048, route?.reasoning.maxBudget ?? 2048)}`
                  : value,
            })}
        />
        {#if budgetMode && route.reasoning.maxBudget}
          <input
            class="field w-full"
            aria-label="Reasoning token budget"
            type="number"
            min="1024"
            max={route.reasoning.maxBudget}
            step="1"
            value={tokens}
            oninput={(event) => {
              draft = { ...selection, reasoning: `budget:${event.currentTarget.value}` };
            }}
            onchange={(event) => {
              const tokens = event.currentTarget.valueAsNumber;
              if (
                Number.isInteger(tokens) &&
                tokens >= 1024 &&
                tokens <= route.reasoning.maxBudget!
              )
                void save({ ...selection, reasoning: `budget:${tokens}` });
            }}
          />
          <span class="text-xs text-zinc-400"
            >1,024–{route.reasoning.maxBudget.toLocaleString('en-US')} tokens</span
          >
        {/if}
      </div>
    {/if}
  </div>
  {#if choosing}
    <section
      class="space-y-2 rounded-lg border border-zinc-800 p-2"
      aria-label="OpenRouter models"
      bind:this={chooser}
    >
      <SearchField
        bind:value={
          () => modelSearch,
          (query) => {
            modelSearch = query;
            visibleModels = 20;
          }
        }
        label="Search OpenRouter models"
        maxlength={256}
      />
      <div class="max-h-56 overflow-y-auto">
        {#each matches.slice(0, visibleModels) as model (model.id)}
          <button
            type="button"
            class="block min-h-11 w-full rounded-md p-2 text-left hover:bg-zinc-800 focus:bg-zinc-800"
            aria-current={selection.model === model.id ? 'true' : undefined}
            onclick={() => chooseModel(model.id)}
          >
            <span class="block text-sm wrap-anywhere text-zinc-100">{model.name}</span>
            <span class="block text-xs wrap-anywhere text-zinc-400">{model.id}</span>
          </button>
        {:else}
          <p class="p-2 text-sm text-zinc-400" role="status">No matching text models.</p>
        {/each}
        {#if matches.length > visibleModels}
          <button
            type="button"
            class="button-secondary m-2"
            onclick={() => {
              visibleModels += 20;
            }}
          >
            Show more ({matches.length - visibleModels})
          </button>
        {/if}
      </div>
    </section>
  {/if}
  {#if modelError || routeError}
    <p class="text-sm wrap-anywhere text-amber-300" role="status">{modelError || routeError}</p>
  {:else if routesLoading}
    <p class="text-xs text-zinc-400" role="status">Loading providers and capabilities…</p>
  {:else if models.length && !selected}
    <p class="text-xs text-amber-300" role="status">
      The saved model is unavailable. Choose another text model.
    </p>
  {:else if modelRoutes.length && !route}
    <p class="text-xs text-amber-300" role="status">
      The saved provider is unavailable. Choose an available provider.
    </p>
  {:else if route && !validEffort}
    <p class="text-xs text-amber-300" role="status">
      {budgetMode
        ? 'Enter a reasoning token budget within the supported range.'
        : 'The saved reasoning effort is unavailable for this provider.'}
    </p>
  {/if}
  {#if selected?.batch}
    <p class="text-xs text-zinc-400">
      Batch results usually arrive within 24 hours. Some providers can take up to 96 hours.
      OpenRouter keeps Batch data for 30 days.
    </p>
  {/if}
  <div class="flex flex-wrap items-center justify-between gap-3">
    {#if route}
      <div class="min-w-0 space-y-1 text-xs text-zinc-400">
        <p>
          {route.id
            ? 'Base pricing · USD per 1M tokens'
            : 'Indicative model pricing · USD per 1M tokens'}
        </p>
        <dl class="flex flex-wrap gap-x-4 gap-y-1 tabular-nums">
          {#each [['Input', route.prices.promptPrice], ['Output', route.prices.completionPrice], ['Cache read', route.prices.cacheReadPrice], ['Cache write', route.prices.cacheWritePrice]] as [label, price] (label)}
            <div class="flex gap-1">
              <dt>{label}</dt>
              <dd class="text-zinc-200">{metadataPrice(price as number | null)}</dd>
            </div>
          {/each}
        </dl>
        {#if route.maxCompletionTokens}
          <p>Provider output limit {route.maxCompletionTokens.toLocaleString('en-US')} tokens</p>
        {/if}
        {#if route.reasoning.mandatory}
          <p>Reasoning is required for this model.</p>
        {/if}
      </div>
    {/if}
    <div class="ml-auto flex flex-wrap items-center gap-2">
      {#if saving}
        <p class="text-xs text-zinc-400" role="status">Saving model settings…</p>
      {:else if saveError}
        <p class="text-xs text-amber-300" role="status">{saveError}</p>
        <button
          class="button-secondary"
          disabled={budgetMode && !validEffort}
          onclick={() => void save(selection)}>Retry saving model</button
        >
      {/if}
      <button
        class="button-secondary"
        disabled={modelsLoading || routesLoading || saving}
        onclick={() => void loadModels(true)}
      >
        {modelsLoading ? 'Loading models…' : 'Refresh catalogue'}
      </button>
    </div>
  </div>
</section>

<script module lang="ts">
  import type { MetadataConfiguration } from '$lib/types/metadata-ai';
  type ModelDraft = Pick<MetadataConfiguration, 'service' | 'model' | 'provider' | 'reasoning'>;
  let draft = $state.raw<ModelDraft>();
  let saving = $state(false);
  let saveError = $state('');
  let saveRequest = 0;
</script>

<script lang="ts">
  import { onMount, tick } from 'svelte';
  import {
    metadataAi,
    metadataModelId,
    metadataModelSelection,
    metadataPrice,
    openChatGptUsage,
    reasoningOptions,
  } from '$lib/services/metadata-ai';
  import type {
    MetadataModel,
    MetadataRoute,
    MetadataService,
  } from '$lib/types/metadata-ai';
  import SearchField from './SearchField.svelte';
  import SelectField from './SelectField.svelte';

  let {
    configuration,
    onsaved,
  }: {
    configuration: MetadataConfiguration;
    onsaved: () => void;
  } = $props();
  const services = [
    { id: 'openrouter', name: 'OpenRouter' },
    { id: 'openai', name: 'OpenAI' },
  ] as const;
  let service = $state<MetadataService>('openrouter');
  let catalogue = $state<Partial<Record<MetadataService, MetadataModel[]>>>({});
  let models = $derived(catalogue[service] ?? []);
  let modelRequest = 0;
  let routes = $state<{ model: string; items: MetadataRoute[] }>();
  let modelError = $state('');
  let routeError = $state('');
  let modelsLoading = $state(false);
  let routesLoading = $state(false);
  let refreshRoutes = $state(0);
  let appliedRefresh = 0;
  let choosing = $state(false);
  let modelSearch = $state('');
  let visibleModels = $state(20);
  let modelChooser = $state<HTMLButtonElement>();
  let chooser = $state<HTMLElement>();
  let selection = $derived({ ...configuration, ...draft });
  let selectedId = $derived(metadataModelId(selection));
  let selected = $derived(catalogue[selection.service]?.find((item) => item.id === selectedId));
  let modelRoutes = $derived(routes?.model === selectedId ? routes.items : []);
  let plan = $derived(selection.service === 'openai' && selection.openAiAuth === 'chatGpt');
  let visibleService = $derived(services.find((item) => item.id === service)!.name);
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
    const target = service;
    const request = ++modelRequest;
    modelError = '';
    if (!refresh && catalogue[target]) {
      modelsLoading = false;
      return;
    }
    modelsLoading = true;
    try {
      const items = await metadataAi.models(target, refresh);
      if (request !== modelRequest) return;
      catalogue[target] = items;
      if (refresh && target === selection.service) refreshRoutes++;
    } catch (error) {
      if (request === modelRequest) modelError = String(error);
    } finally {
      if (request === modelRequest) modelsLoading = false;
    }
  }

  onMount(() => {
    service = selection.service;
    void loadModels();
  });

  function browse(target: MetadataService) {
    service = target;
    visibleModels = 20;
    modelSearch = '';
    void loadModels();
  }

  $effect(() => {
    const model = selectedId;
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
      chooser?.querySelector('button')?.focus({ preventScroll: true });
    }
  }

  function chooseModel(id: string) {
    if (selectedId !== id)
      void save({
        ...selection,
        service,
        model: metadataModelSelection(id, service),
        provider: '',
        reasoning: 'default',
      });
    choosing = false;
    modelChooser?.focus();
  }

  function modelDraft({ service, model, provider, reasoning }: MetadataConfiguration): ModelDraft {
    return { service, model, provider, reasoning };
  }

  async function save(next: MetadataConfiguration) {
    const request = ++saveRequest;
    const submitted = modelDraft(next);
    draft = submitted;
    saving = true;
    saveError = '';
    try {
      await metadataAi.setModel({
        model: metadataModelId(next),
        provider: next.provider,
        reasoning: next.reasoning,
      });
      if (request === saveRequest) {
        if (draft === submitted) draft = undefined;
        onsaved();
      }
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
        aria-label="Choose extraction model"
        title={selectedId}
        aria-expanded={choosing}
        onclick={() => void toggleChooser()}
        ><span class="block truncate">{selected?.name ?? (selectedId || 'Choose a model')}</span
        ></button
      >
    </div>
    {#if modelRoutes.length && selection.service === 'openrouter'}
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
    {#if route && selection.service === 'openai'}
      <div class="grid min-w-0 content-start gap-1.5">
        <span class="text-xs text-zinc-400">Connection</span>
        <p class="text-sm">{route.name}</p>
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
              draft = { ...modelDraft(selection), reasoning: `budget:${event.currentTarget.value}` };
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
      aria-label="Model catalogue"
      bind:this={chooser}
    >
      <div class="flex flex-wrap gap-2" role="group" aria-label="Model service">
        {#each services as item (item.id)}
          <button
            type="button"
            class="min-h-10 rounded-full border px-3 text-sm {service === item.id
              ? 'border-emerald-400/30 bg-emerald-400/10 text-emerald-300'
              : 'border-zinc-800 text-zinc-400 hover:border-zinc-600 hover:text-white'}"
            aria-pressed={service === item.id}
            onclick={() => browse(item.id)}>{item.name}</button
          >
        {/each}
      </div>
      <SearchField
        bind:value={
          () => modelSearch,
          (query) => {
            modelSearch = query;
            visibleModels = 20;
          }
        }
        label={`Search ${visibleService} models`}
        placeholder="Search models"
        maxlength={256}
      />
      <div class="max-h-56 overflow-y-auto">
        {#each matches.slice(0, visibleModels) as model (model.id)}
          <button
            type="button"
            class="block min-h-11 w-full rounded-md p-2 text-left hover:bg-zinc-800 focus:bg-zinc-800"
            aria-current={selectedId === model.id ? 'true' : undefined}
            onclick={() => chooseModel(model.id)}
          >
            <span class="block text-sm wrap-anywhere text-zinc-100">{model.name}</span>
            <span class="block text-xs wrap-anywhere text-zinc-400">{model.id}</span>
          </button>
        {:else}
          {#if modelsLoading}
            <p class="p-2 text-sm text-zinc-400" role="status">Loading models…</p>
          {:else if !modelError}
            <p class="p-2 text-sm text-zinc-400" role="status">No matching text models.</p>
          {/if}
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
  {:else if selectedId && catalogue[selection.service] && !selected}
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
    {#if plan && selectedId}
      <div class="flex flex-wrap items-center gap-2 text-xs text-zinc-400">
        <p>Using ChatGPT plan</p>
        <button type="button" class="underline" onclick={openChatGptUsage}>Manage usage</button>
      </div>
    {:else if route}
      <div class="min-w-0 space-y-1 text-xs text-zinc-400">
        <p>
          {route.id || selection.service === 'openai'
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
        <button
          class="button-secondary"
          onclick={() => { draft = undefined; saveError = ''; }}>Discard changes</button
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

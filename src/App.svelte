<script lang="ts">
  import EditorView from "./windows/EditorView.svelte";
  import GalleryView from "./windows/GalleryView.svelte";
  import InputHudView from "./windows/InputHudView.svelte";
  import OverlayView from "./windows/OverlayView.svelte";
  import PinView from "./windows/PinView.svelte";
  import QuickAccessView from "./windows/QuickAccessView.svelte";
  import RecordBarView from "./windows/RecordBarView.svelte";
  import ScrollBarView from "./windows/ScrollBarView.svelte";
  import ScrollFrameView from "./windows/ScrollFrameView.svelte";
  import SettingsView from "./windows/SettingsView.svelte";

  const params = new URLSearchParams(window.location.search);
  const view = params.get("view") ?? "settings";
</script>

{#if view === "overlay"}
  <OverlayView />
{:else if view === "quick-access"}
  <QuickAccessView />
{:else if view === "gallery"}
  <GalleryView />
{:else if view === "scroll-frame"}
  <ScrollFrameView />
{:else if view === "input-hud"}
  <InputHudView />
{:else if view === "record-bar"}
  <RecordBarView />
{:else if view === "scroll-bar"}
  <ScrollBarView />
{:else if view === "editor"}
  <EditorView />
{:else if view === "pin"}
  <PinView />
{:else}
  <SettingsView />
{/if}

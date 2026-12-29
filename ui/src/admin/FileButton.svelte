<!-- A button that asks for files. -->
<script lang="ts">
  let {
    text,
    multiple = false,
    disabled = false,
    onFiles,
  }: {
    text: string;
    multiple?: boolean;
    disabled?: boolean;
    onFiles: (files: File[]) => void;
  } = $props();

  let input = $state<HTMLInputElement>();

  function chosen() {
    const files = Array.from(input?.files ?? []);
    if (input) {
      // The same file can be chosen again.
      input.value = '';
    }
    if (files.length > 0) {
      onFiles(files);
    }
  }
</script>

<button type="button" {disabled} onclick={() => input?.click()}>{text}</button>
<input type="file" hidden {multiple} bind:this={input} onchange={chosen} />

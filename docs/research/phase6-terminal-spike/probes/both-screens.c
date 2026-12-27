#include <ghostty/vt.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static void require(GhosttyResult result, const char *what) {
  if (result != GHOSTTY_SUCCESS) {
    fprintf(stderr, "FAIL %s: GhosttyResult=%d\n", what, (int)result);
    exit(2);
  }
}

static void write_str(GhosttyTerminal terminal, const char *text) {
  ghostty_terminal_vt_write(terminal, (const uint8_t *)text, strlen(text));
}

static char *format_active(GhosttyTerminal terminal) {
  GhosttyFormatter formatter = NULL;
  require(ghostty_formatter_terminal_new(NULL, &formatter, terminal), "formatter_new");
  uint8_t *bytes = NULL;
  size_t len = 0;
  require(ghostty_formatter_format_alloc(formatter, NULL, &bytes, &len), "format_alloc");
  char *text = malloc(len + 1);
  if (!text) exit(2);
  memcpy(text, bytes, len);
  text[len] = '\0';
  ghostty_free(NULL, bytes, len);
  ghostty_formatter_free(formatter);
  return text;
}

static int contains(const char *text, const char *needle) {
  return strstr(text, needle) != NULL;
}

static int run_case(int snapshot_active_alt) {
  GhosttyTerminal original = NULL;
  require(ghostty_terminal_new(NULL, &original, 80, 6), "terminal_new");
  size_t continuation = 4096;
  require(ghostty_terminal_set(original, GHOSTTY_TERMINAL_OPT_CONTINUATION_MAX_BYTES, &continuation), "continuation");

  write_str(original, "PRIMARY-MARKER\r\n");
  write_str(original, "\x1b[?47h");
  write_str(original, "ALTERNATE-MARKER\r\n");
  if (!snapshot_active_alt) write_str(original, "\x1b[?47l");

  uint8_t *snapshot = NULL;
  size_t snapshot_len = 0;
  require(ghostty_snapshot_encode_alloc(original, NULL, &snapshot, &snapshot_len), "snapshot_encode");
  ghostty_terminal_free(original);

  GhosttySnapshotDecoder decoder = NULL;
  require(ghostty_snapshot_decoder_new_buf(NULL, &decoder, snapshot, snapshot_len), "decoder_new");
  GhosttyTerminal restored = NULL;
  require(ghostty_snapshot_decoder_decode(decoder, &restored), "decoder_decode");
  ghostty_snapshot_decoder_free(decoder);

  char *active = format_active(restored);
  int active_ok = snapshot_active_alt ? contains(active, "ALTERNATE-MARKER") : contains(active, "PRIMARY-MARKER");
  printf("case active=%s snapshot=%zu active-screen=%s\n", snapshot_active_alt ? "alternate" : "primary", snapshot_len, active_ok ? "OK" : "FAIL");
  if (!active_ok) printf("active text:\n%s\n", active);
  free(active);

  write_str(restored, snapshot_active_alt ? "\x1b[?47l" : "\x1b[?47h");
  char *other = format_active(restored);
  int other_ok = snapshot_active_alt ? contains(other, "PRIMARY-MARKER") : contains(other, "ALTERNATE-MARKER");
  printf("case active=%s other-screen=%s\n", snapshot_active_alt ? "alternate" : "primary", other_ok ? "OK" : "FAIL");
  if (!other_ok) printf("other text:\n%s\n", other);
  free(other);

  ghostty_terminal_free(restored);
  ghostty_free(NULL, snapshot, snapshot_len);
  return active_ok && other_ok ? 0 : 1;
}

int main(void) {
  int a = run_case(1);
  int b = run_case(0);
  if (a == 0 && b == 0) {
    puts("PASS both screens survive snapshot encode/decode in both active-screen cases");
    return 0;
  }
  puts("FAIL both-screen probe");
  return 1;
}

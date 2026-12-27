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
static void resize(GhosttyTerminal terminal, uint16_t cols, uint16_t rows) {
  require(ghostty_terminal_resize(terminal, cols, rows, 9, 18), "resize");
}
static void expect_dims(GhosttyTerminal terminal, uint16_t cols, uint16_t rows) {
  uint16_t actual_cols = 0, actual_rows = 0;
  require(ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_COLS, &actual_cols), "get_cols");
  require(ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_ROWS, &actual_rows), "get_rows");
  if (actual_cols != cols || actual_rows != rows) {
    fprintf(stderr, "FAIL dimensions: got %ux%u expected %ux%u\n", actual_cols, actual_rows, cols, rows);
    exit(1);
  }
  printf("dims=%ux%u OK\n", actual_cols, actual_rows);
}
static int active_contains(GhosttyTerminal terminal, const char *needle) {
  GhosttyFormatter formatter = NULL;
  require(ghostty_formatter_terminal_new(NULL, &formatter, terminal), "formatter_new");
  uint8_t *bytes = NULL;
  size_t len = 0;
  require(ghostty_formatter_format_alloc(formatter, NULL, &bytes, &len), "format");
  int found = 0;
  for (size_t i = 0; i + strlen(needle) <= len; i++) {
    if (memcmp(bytes + i, needle, strlen(needle)) == 0) { found = 1; break; }
  }
  ghostty_free(NULL, bytes, len);
  ghostty_formatter_free(formatter);
  return found;
}

int main(void) {
  GhosttyTerminal terminal = NULL;
  require(ghostty_terminal_new(NULL, &terminal, 80, 24), "terminal_new");
  size_t continuation = 4096;
  require(ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_CONTINUATION_MAX_BYTES, &continuation), "continuation");
  write_str(terminal, "RESIZE-MARKER");
  const uint16_t sizes[][2] = {{132,40},{40,10},{80,24},{20,5},{500,200},{500,200}};
  for (size_t i = 0; i < sizeof(sizes)/sizeof(sizes[0]); i++) {
    resize(terminal, sizes[i][0], sizes[i][1]);
    expect_dims(terminal, sizes[i][0], sizes[i][1]);
    if (!active_contains(terminal, "RESIZE-MARKER")) {
      fprintf(stderr, "FAIL primary content after resize %zu\n", i);
      return 1;
    }
  }
  GhosttyResult zero = ghostty_terminal_resize(terminal, 0, 0, 9, 18);
  if (zero == GHOSTTY_SUCCESS) {
    fprintf(stderr, "FAIL zero resize was accepted\n");
    return 1;
  }
  expect_dims(terminal, 500, 200);
  printf("zero-resize rejected without dimension change: OK\n");

  write_str(terminal, "\x1b[?47h");
  write_str(terminal, "ALT-MARKER");
  resize(terminal, 132, 40);
  expect_dims(terminal, 132, 40);
  if (!active_contains(terminal, "ALT-MARKER")) {
    fprintf(stderr, "FAIL alternate content after resize\n");
    return 1;
  }

  uint8_t *snapshot = NULL;
  size_t snapshot_len = 0;
  require(ghostty_snapshot_encode_alloc(terminal, NULL, &snapshot, &snapshot_len), "snapshot_encode");
  GhosttySnapshotDecoder decoder = NULL;
  require(ghostty_snapshot_decoder_new_buf(NULL, &decoder, snapshot, snapshot_len), "decoder_new");
  GhosttyTerminal restored = NULL;
  require(ghostty_snapshot_decoder_decode(decoder, &restored), "decoder_decode");
  expect_dims(restored, 132, 40);
  if (!active_contains(restored, "ALT-MARKER")) {
    fprintf(stderr, "FAIL alternate content after snapshot\n");
    return 1;
  }
  puts("PASS resize/effective-dimensions/snapshot probe");
  ghostty_snapshot_decoder_free(decoder);
  ghostty_terminal_free(restored);
  ghostty_free(NULL, snapshot, snapshot_len);
  ghostty_terminal_free(terminal);
  return 0;
}

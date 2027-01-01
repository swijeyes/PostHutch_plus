#ifndef POSTHUTCH_CAPI_H
#define POSTHUTCH_CAPI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct PosthutchCoreHandle PosthutchCoreHandle;

/* Callback invoked on background threads when the Rust core emits a CoreEvent (JSON string). */
typedef void (*XmailEventCallback)(const char *event_json, void *user_data);

/* Opens the Posthutch+ core against `data_dir` (UTF-8 path).
 * `use_memory_secrets`: 0 = OS keychain, non-zero = ephemeral in-memory secrets (tests/snapshots).
 * Returns NULL on error and populates `*out_err` (free with `posthutch_string_free`). */
PosthutchCoreHandle *posthutch_core_open(const char *data_dir,
                                 int use_memory_secrets,
                                 XmailEventCallback callback,
                                 void *user_data,
                                 char **out_err);

/* Closes and frees the handle. Safe to call with NULL. */
void posthutch_core_close(PosthutchCoreHandle *handle);

/* Invokes a JSON-encoded command on the core.
 * Returns 0 on success and populates `*out_json` (free with `posthutch_string_free`).
 * Returns non-zero on error and populates `*out_err` (free with `posthutch_string_free`). */
int posthutch_core_call(PosthutchCoreHandle *handle,
                    const char *method,
                    const char *params_json,
                    char **out_json,
                    char **out_err);

/* Fetches an inline `cid:` part as raw bytes.
 * Returns 0 on success (`*out_mime` and `*out_data`/`*out_len` set; if not found, `*out_data` is NULL and `*out_len` is 0).
 * Free `*out_mime` with `posthutch_string_free` and `*out_data` with `posthutch_bytes_free`. */
int posthutch_core_inline_part(PosthutchCoreHandle *handle,
                           int64_t message_id,
                           const char *content_id,
                           char **out_mime,
                           uint8_t **out_data,
                           size_t *out_len,
                           char **out_err);

/* Fetches an attachment as raw bytes + filename/mime.
 * Free `*out_filename` and `*out_mime` with `posthutch_string_free`, and `*out_data` with `posthutch_bytes_free`. */
int posthutch_core_attachment_data(PosthutchCoreHandle *handle,
                               int64_t message_id,
                               uint32_t index,
                               char **out_filename,
                               char **out_mime,
                               uint8_t **out_data,
                               size_t *out_len,
                               char **out_err);

/* Frees a UTF-8 string returned by `posthutch_core_*`. Safe to call with NULL. */
void posthutch_string_free(char *ptr);

/* Frees a byte buffer returned by `posthutch_core_*`. Safe to call with NULL. */
void posthutch_bytes_free(uint8_t *ptr, size_t len);

#ifdef __cplusplus
}
#endif

#endif /* POSTHUTCH_CAPI_H */

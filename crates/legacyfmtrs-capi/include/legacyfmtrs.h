#ifndef LEGACYFMTRS_H
#define LEGACYFMTRS_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct LegacyFmtrsHandle LegacyFmtrsHandle;

/* Container format codes */
#define LEGACYFMTRS_FMT_UNKNOWN 0
#define LEGACYFMTRS_FMT_FLV     1
#define LEGACYFMTRS_FMT_AVI     2
#define LEGACYFMTRS_FMT_ASF     3
#define LEGACYFMTRS_FMT_NUT     4

/* Status codes */
#define LEGACYFMTRS_OK                   0
#define LEGACYFMTRS_ERR_NULL            -1
#define LEGACYFMTRS_ERR_TRUNCATED       -2
#define LEGACYFMTRS_ERR_SIGNATURE       -3
#define LEGACYFMTRS_ERR_MALFORMED       -4
#define LEGACYFMTRS_ERR_OVERFLOW        -5
#define LEGACYFMTRS_ERR_LIMIT           -6
#define LEGACYFMTRS_ERR_PREV_TAG_SIZE   -7
#define LEGACYFMTRS_ERR_UNKNOWN_FORMAT  -8
#define LEGACYFMTRS_ERR_BUFFER_TOO_SMALL -9
#define LEGACYFMTRS_ERR_PANIC          -100

uint32_t legacyfmtrs_abi_version(void);
const char *legacyfmtrs_version_string(void);
const char *legacyfmtrs_status_message(int32_t code);

int32_t legacyfmtrs_detect_format(const uint8_t *data, size_t len);
int32_t legacyfmtrs_inspect(const uint8_t *data, size_t len, LegacyFmtrsHandle **out_handle);
void legacyfmtrs_handle_free(LegacyFmtrsHandle *handle);

int32_t legacyfmtrs_handle_format(const LegacyFmtrsHandle *handle);
uint32_t legacyfmtrs_handle_stream_count(const LegacyFmtrsHandle *handle);
uint64_t legacyfmtrs_handle_packet_count(const LegacyFmtrsHandle *handle);
double legacyfmtrs_handle_duration_ms(const LegacyFmtrsHandle *handle);
int64_t legacyfmtrs_handle_summary_json(const LegacyFmtrsHandle *handle, uint8_t *buf, size_t buf_len);

#ifdef __cplusplus
}
#endif

#endif /* LEGACYFMTRS_H */

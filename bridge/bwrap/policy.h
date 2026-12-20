#ifndef NARON_BWRAP_POLICY_H
#define NARON_BWRAP_POLICY_H

#include <limits.h>
#include <stdbool.h>
#include <stddef.h>
#include <sys/types.h>

enum rule_kind {
    RULE_RO_BIND,
    RULE_RW_BIND,
    RULE_DEV,
    RULE_TMPFS_DENY,
    RULE_TMPFS_RO,
    RULE_TMPFS_RW,
    RULE_FILE,
};

struct mount_rule {
    enum rule_kind kind;
    char dst[PATH_MAX];
    size_t dst_len;
    char src[PATH_MAX];
    size_t src_len;
    bool writable;
    bool active;
};

enum env_op_kind {
    ENV_SET,
    ENV_UNSET,
};

struct env_op {
    enum env_op_kind kind;
    char *key;
    char *val;
};

struct bwrap_config {
    struct mount_rule *rules;
    size_t rule_count;
    size_t rule_cap;
    char temp_root[PATH_MAX];
    unsigned temp_seq;

    bool show_help;
    bool show_version;
    bool unshare_net;
    const char *codex_home;
    bool die_with_parent;
    bool new_session;
    bool cap_drop_all;
    bool clearenv;

    struct env_op *env_ops;
    size_t env_count;
    size_t env_cap;

    const char *argv0;
    const char *chdir_path;
    int cmd_argc;
    char **cmd_argv;
};

void policy_init(struct bwrap_config *cfg);
void policy_cleanup(struct bwrap_config *cfg);
int policy_parse_args(struct bwrap_config *cfg, int argc, char **argv);

/* Normalize an absolute path (collapsing //, ., .., trailing /). */
bool policy_normalize_path(const char *in, char *out, size_t cap);

/* Canonicalize the longest existing prefix of `in` and append the non-existing tail. */
bool policy_canonicalize_existing_prefix(const char *in, char *out, size_t cap);

/* Return the winning mount rule for an already-normalized absolute path, or NULL. */
const struct mount_rule *policy_lookup(const struct bwrap_config *cfg, const char *path);

/* True if any active non-writable rule sits strictly inside `dir_path`. */
bool policy_has_protected_descendant(const struct bwrap_config *cfg, const char *dir_path);

/* Map a logical canonical path through `rule` into a host path. */
bool policy_map_to_host(const struct mount_rule *rule, const char *logical,
                        char *out, size_t cap);

/* True if `logical` is a safe writable character device under a RULE_DEV mount. */
bool policy_is_safe_dev_write(const char *logical);

void policy_print_help(const char *prog);
void policy_print_version(void);

#endif

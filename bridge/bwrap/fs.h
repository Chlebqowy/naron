#ifndef NARON_BWRAP_FS_H
#define NARON_BWRAP_FS_H

#include "policy.h"

#include <linux/seccomp.h>
#include <stdbool.h>
#include <sys/types.h>

/*
 * Handle one seccomp user notification request.
 * Sends either SECCOMP_IOCTL_NOTIF_ADDFD or SECCOMP_IOCTL_NOTIF_SEND directly
 * (or dispatches a detached thread for a potentially-blocking FIFO open).
 * Returns 0 on normal handling (including tracee death ENOENT), -1 on fatal listener error.
 */
int fs_handle_notif(int listener, pid_t supervisor_pid, const struct bwrap_config *cfg,
                    const struct seccomp_notif *req);

#endif

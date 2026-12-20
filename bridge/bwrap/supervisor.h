#ifndef NARON_BWRAP_SUPERVISOR_H
#define NARON_BWRAP_SUPERVISOR_H

#include "policy.h"

#include <sys/types.h>

/* Run the seccomp-unotify event loop until the child exits and return its exit code. */
int supervisor_run(int listener, pid_t child_pid, const struct bwrap_config *cfg);

#endif

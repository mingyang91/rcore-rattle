#!/usr/bin/env bash
# Build the user tests up to ch6, ten programs of ch7, those of ch8 but the coroutines, and the checker from the reference repositories, at pinned commits.
#
# Usage: scripts/build-user.sh WORKDIR
#
# WORKDIR/user and WORKDIR/checker are clones of the two repositories; the script clones them if
# they are missing and checks out the pinned commits. It then builds the tests offline, with the
# crates and Cargo.lock that the checker ships, and leaves:
#   WORKDIR/elf/NAME.elf   the ch2 to ch6 tests, which the checker's `make test CHAPTER=6` builds; of ch7 the initial process, the
#                          shell and cat, which take arguments, the three tests of pipes, the three of signals, and the one that runs others; and
#                          those of ch8 that its ch8b.py and ch8.py look for, with ch8b_race_adder_atomic and the shell of ch8
#   WORKDIR/check/         the checker's patterns, one file for each chapter
# It builds this repository's own tests, tests/*.rs, beside them, and udp and tcp_simplehttp, two programs of ch9. The first repository has neither them nor
# the functions connect, listen and accept that they call: the programs come from the tutorial's own repository, which WORKDIR/tutorial is a clone of, and the functions are
# added here. One part of ch7b_sig_tests is changed so that a child cannot end before its parent has sent it a signal.
# As the checker does, every "OK" and "passed" in the tests and patterns gets a random suffix, so
# that a kernel cannot print them itself.
set -euo pipefail

USER_REPO=https://github.com/LearningOS/rCore-Tutorial-Test-2025S.git
USER_COMMIT=e9dc7d5b9d23c959a96ab23079b896a272bc8be3
CHECKER_REPO=https://github.com/LearningOS/rCore-Tutorial-Checker-2025S.git
CHECKER_COMMIT=56e1e716421302fd8f2b165172095b0a42276a91
TUTORIAL_REPO=https://github.com/rcore-os/rCore-Tutorial-v3.git
TUTORIAL_COMMIT=2a4c7c2cc3e99dc6c6366d8910ddbed422174443
TOOLCHAIN=nightly-2024-05-02
TARGET=riscv64gc-unknown-none-elf

work=$(cd "${1:?WORKDIR}" && pwd)
cd "$(dirname "$0")/.."

checkout() { # <repository> <commit> <dir>
  [ -d "$3/.git" ] || git clone -q "$1" "$3"
  git -C "$3" checkout -q --force "$2"
  [ "$(git -C "$3" rev-parse HEAD)" = "$2" ]
}
checkout "$USER_REPO" "$USER_COMMIT" "$work/user"
checkout "$CHECKER_REPO" "$CHECKER_COMMIT" "$work/checker"

# A fresh copy of the tests, so that the clone stays at its commit.
build=$work/build
rm -rf "$build" "$work/elf" "$work/check"
mkdir -p "$build" "$work/elf"
cp -r "$work/user/." "$build/"
rm -rf "$build/.git"
# Only the two files are fetched.
[ -d "$work/tutorial" ] || git clone -q --bare --filter=blob:none "$TUTORIAL_REPO" "$work/tutorial"
for name in udp tcp_simplehttp; do
  git -C "$work/tutorial" show "$TUTORIAL_COMMIT:user/src/bin/$name.rs" > "$build/src/bin/$name.rs"
done
cat >> "$build/src/syscall.rs" <<'END'

pub fn connect(ip: u32, sport: u16, dport: u16) -> isize {
    syscall(29, [ip as usize, sport as usize, dport as usize])
}

pub fn listen(port: u16) -> isize {
    syscall(30, [port as usize, 0, 0])
}

pub fn accept(fd: usize) -> isize {
    syscall(31, [fd, 0, 0])
}
END
# A child of this test may run to its end before its parent calls kill, if the timer interrupts the parent in or just after fork. The kill then fails, as a zombie gets
# no signals, and the zombie, which nobody waits for, goes to the initial process, the test itself, which takes its exit code for that of the next part. Here the child
# waits for the end of a pipe, which comes when the parent has sent the signal, or has ended. Without an exact match the patch fails, and so does this script.
patch -s -F0 "$build/src/bin/ch7b_sig_tests.rs" <<'END'
--- ch7b_sig_tests.rs
+++ ch7b_sig_tests.rs
@@ -34,19 +34,27 @@
 }
 
 fn user_sig_test_multiprocsignals() {
+    let mut pipe_fd = [0usize; 2];
+    if pipe(&mut pipe_fd) < 0 {
+        panic!("Pipe failed!");
+    }
     let pid = fork();
     if pid == 0 {
+        close(pipe_fd[1]);
         let mut new = SignalAction::default();
         let mut old = SignalAction::default();
         new.handler = func as usize;
         if sigaction(SIGUSR1, Some(&new), Some(&mut old)) < 0 {
             panic!("Sigaction failed!");
         }
+        read(pipe_fd[0], &mut [0u8; 1]);
     } else {
+        close(pipe_fd[0]);
         if kill(pid as usize, SIGUSR1) < 0 {
             println!("Kill failed!");
             exit(1);
         }
+        close(pipe_fd[1]);
         let mut exit_code = 0;
         wait(&mut exit_code);
     }
END
cp tests/*.rs "$build/src/bin/"
cp -r "$work/checker/vendor/user-vendor" "$build/vendor"
cp "$work/checker/overwrite/user-Cargo.lock" "$build/Cargo.lock"
cat "$work/checker/overwrite/user-config.toml" >> "$build/.cargo/config.toml"
cp -r "$work/checker/check" "$work/check"

suffix=$((RANDOM * 2 + RANDOM % 2))
find "$build/src/bin" "$work/check" -type f \( -name '*.rs' -o -name '*.py' \) \
  -exec sed -i -e "s/OK/OK$suffix/g" -e "s/passed/passed$suffix/g" {} +

(cd "$build" && cargo "+$TOOLCHAIN" build --quiet --release --offline)

for source in "$build"/src/bin/{ch[23456]*,ch7b_{initproc,user_shell,cat,pipetest,pipe_large_test,run_pipe_test,sig_simple,sig_simple2,sig_tests,usertest},ch8b_{threads,threads_arg,race_adder_atomic,race_adder_mutex_spin,mpsc_sem,sync_sem,test_condvar,phil_din_mutex,user_shell,usertest},ch8_{usertest,deadlock_{mutex1,sem1,sem2}},udp,tcp_simplehttp}.rs tests/*.rs; do
  name=$(basename "$source" .rs)
  cp "$build/target/$TARGET/release/$name" "$work/elf/$name.elf"
done
echo "built $(ls "$work/elf" | wc -l) tests into $work/elf"

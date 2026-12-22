# Source after preparing the armhf sysroot on Ubuntu 24.04.
export DSVITA_SYSROOT="${DSVITA_SYSROOT:-/sysroot}"
export LIBCLANG_PATH=/usr/lib/llvm-18/lib
export CC_thumbv7neon_unknown_linux_gnueabihf=clang-21
export AR_thumbv7neon_unknown_linux_gnueabihf=llvm-ar-21
export CFLAGS_thumbv7neon_unknown_linux_gnueabihf="--sysroot=$DSVITA_SYSROOT"
export CXXFLAGS_thumbv7neon_unknown_linux_gnueabihf="--sysroot=$DSVITA_SYSROOT"
export CARGO_TARGET_THUMBV7NEON_UNKNOWN_LINUX_GNUEABIHF_RUNNER="qemu-arm -L $DSVITA_SYSROOT"
export CARGO_INCREMENTAL=0

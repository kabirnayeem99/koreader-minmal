# A native arm64 system that runs the Kindle's 32-bit ARM programs under qemu-user,
# because Apple Silicon cannot execute AArch32 itself.
FROM debian:bookworm-slim
# en_US.UTF-8 is the locale koreader.sh exports; without it sdcv falls back to "C".
RUN dpkg --add-architecture armhf \
 && apt-get update \
 && apt-get install -y --no-install-recommends \
      locales python3 qemu-user time libc6:armhf libgcc-s1:armhf libstdc++6:armhf zlib1g:armhf \
 && localedef -i en_US -f UTF-8 en_US.UTF-8 \
 && rm -rf /var/lib/apt/lists/*

#!/bin/sh
# dev helper: run the CLI against the locally built firmware
S=/tmp/claude-0/s/656306444738/scratchpad; B=$S/crosspoint-reader/.pio/build/x4c
exec ./target/release/xtemu-cli $B/firmware.bin --elf $B/firmware.elf --elf $S/rom/esp32s3_rev0_rom.elf "$@"

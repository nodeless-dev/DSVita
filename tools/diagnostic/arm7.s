.syntax unified
.arm
.global _start
_start:
    ldr r0, =0x04000500
    ldr r1, =0x807f
    strh r1, [r0]
    ldr r0, =0x04000480
    ldr r1, =0xed68        @ PSG, about 440 Hz
    strh r1, [r0, #8]
    ldr r1, =0xe3400010    @ start square wave, centered, low volume
    str r1, [r0]
loop:
    add r8, r8, #1
    b loop

.syntax unified
.arm
.global _start
_start:
    ldr r0, =0x04000247
    ldr r1, =0x03008000     @ above boot DTCM
    add r2, r1, #0x4000
    mov r3, #0
    strb r3, [r0]
    mov r4, #42
    mov r5, #83
    str r4, [r1]
    str r5, [r2]
    mov r3, #1
    strb r3, [r0]
    ldr r6, [r1]
    cmp r6, r5
    bne fail
    ldr r6, [r2]
    cmp r6, r5
    bne fail
    mov r3, #2
    strb r3, [r0]
    ldr r6, [r1]
    cmp r6, r4
    bne fail
    mov r3, #3
    strb r3, [r0]
    str r5, [r1]
    ldr r6, [r1]
    cmp r6, #0
    bne fail
    mov r3, #0
    strb r3, [r0]
    ldr r6, [r1]
    cmp r6, r4
    bne fail
    mov r10, #0x51
    ldr r7, =0x83e083e0
    b display
fail:
    mov r10, #0xee
    ldr r7, =0x801f801f
display:
    mov r3, #3
    strb r3, [r0]
    ldr r0, =0x04000000
    mov r1, #0x80
    strb r1, [r0, #0x240]   @ bank A, LCDC
    mov r1, #0x20000
    str r1, [r0]
    ldr r0, =0x04000304
    ldr r1, =0x8203
    strh r1, [r0]
    ldr r0, =0x06800000
    mov r1, #0x6000
fill:
    str r7, [r0], #4
    subs r1, r1, #1
    bne fill
loop:
    add r9, r9, #1
    b loop

# Long mode, CPL0, identity-mapped LOAD segments, interrupts masked.
.section .text.start,"ax"
.global _start, x_exit, x_fault, x_interrupt
_start:
    cli
    cld
    leaq stack_top(%rip), %rsp
    xorq %rbp, %rbp
    leaq idt(%rip), %rdi
    leaq x_fault(%rip), %rax
    movw %cs, %dx
    xorl %ecx, %ecx
1:
    cmpl $32, %ecx
    jne 2f
    leaq x_interrupt(%rip), %rax
2:
    movw %ax, (%rdi)
    movw %dx, 2(%rdi)
    movl $0x8e00, 4(%rdi)
    movq %rax, %rsi
    shrq $16, %rsi
    movw %si, 6(%rdi)
    movq $0, 8(%rdi)
    addq $16, %rdi
    incl %ecx
    cmpl $256, %ecx
    jne 1b
    lidt descriptor(%rip)
    call x_entry
    jmp x_exit
x_fault:
    movl $2, %edx
    jmp stopped
x_interrupt:
    movl $3, %edx
stopped:
    leaq stack_top(%rip), %rsp
    xorl %eax, %eax
x_exit:
    cli
    hlt
    jmp x_exit
.section .rodata
descriptor:
    .short 4095
    .quad idt

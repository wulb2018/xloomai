# Single invocation. Align upward and remember the previous cursor before
# the returned block. Non-top frees stay reserved until invocation exit.
.data
.balign 8
cursor: .quad arena
.text
.global x_get, x_put
x_get:
    movq cursor(%rip), %rcx
    leaq 7(%rcx,%rsi), %rax
    negq %rsi
    andq %rsi, %rax
    leaq (%rax,%rdi), %r8
    leaq arena_end(%rip), %r9
    cmpq %r9, %r8
    ja 1f
    movq %rcx, -8(%rax)
    movq %r8, cursor(%rip)
    ret
1:
    xorl %eax, %eax
    ret
x_put:
    leaq (%rdi,%rsi), %rax
    cmpq cursor(%rip), %rax
    jne 1f
    movq -8(%rdi), %rax
    movq %rax, cursor(%rip)
1:
    ret

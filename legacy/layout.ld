ENTRY(start)
SECTIONS {
    . = 0x10000;
    .text : { KEEP(*(.start)) *(.text*) }
    .rodata : { *(.rodata*) }
    .data : { *(.data*) *(.got*) }
    .bss : { *(.bss*) }
    ASSERT(. < 0x60000, "BIOS loader exceeds low memory budget")
    /DISCARD/ : { *(.eh_frame*) *(.comment*) *(.note*) }
}

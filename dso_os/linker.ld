/* Static MakepadOS image of the scope, aarch64: a non-relocatable executable at 1 GiB (inside the
   small code model). There is no compiler in it, so none of the JIT host's tables or its hot/cold
   split. PF_MAKEPAD_HOT (0x100000) marks what the kernel reads ahead before the entry; the unwind
   tables are paged in on use. It does not change page permissions. */
ENTRY(_start)

PHDRS {
    text    PT_LOAD FLAGS(0x100005);
    rodata  PT_LOAD FLAGS(0x100004);
    data    PT_LOAD FLAGS(0x100006);
    unwind  PT_LOAD FLAGS(4);
    tls     PT_TLS FLAGS(4);
    ehframe PT_GNU_EH_FRAME FLAGS(4);
    stack   PT_GNU_STACK FLAGS(6);
}

SECTIONS {
    . = 0x40000000;

    .text ALIGN(16384) : {
        KEEP(*(.text._start))
        *(.text .text.*)
    } :text

    .rodata ALIGN(65536) : { *(.rodata .rodata.*) } :rodata

    . = ALIGN(65536);
    .tdata : { *(.tdata .tdata.*) } :data :tls
    .tbss : { *(.tbss .tbss.*) *(.tcommon) } :data :tls

    /* `boot_static_app` runs the constructors: std's argv and the script VM's registrations. */
    .init_array : {
        __init_array_start = .;
        KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*)))
        KEEP(*(.init_array))
        __init_array_end = .;
    } :data
    .fini_array : { KEEP(*(.fini_array .fini_array.*)) } :data
    .data.rel.ro : { *(.data.rel.ro .data.rel.ro.*) } :data
    .got : { *(.got .got.*) } :data
    .got.plt : { *(.got.plt .got.plt.*) } :data
    .data : { *(.data .data.*) } :data
    .bss : {
        *(.bss .bss.*)
        *(COMMON)
    } :data

    .eh_frame_hdr ALIGN(65536) : { *(.eh_frame_hdr) } :unwind :ehframe
    .eh_frame : { KEEP(*(.eh_frame)) } :unwind
    .gcc_except_table : { *(.gcc_except_table .gcc_except_table.*) } :unwind

    /DISCARD/ : {
        *(.note .note.*)
        *(.comment*)
    }
}

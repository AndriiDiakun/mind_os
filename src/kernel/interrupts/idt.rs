use crate::kernel::utils::sync::SpinMutex;
use super::dispatch;
use super::exceptions;
use core::cell::UnsafeCell;
use x86_64::instructions::interrupts::without_interrupts;
use x86_64::structures::idt::{InterruptDescriptorTable, InterruptStackFrame};

static IDT: SpinMutex<UnsafeCell<Option<InterruptDescriptorTable>>> =
    SpinMutex::new(UnsafeCell::new(None));

macro_rules! fatal_entry {
    ($table:ident.$field:ident, $name:expr) => {{
        extern "x86-interrupt" fn wrapper(frame: InterruptStackFrame) {
            exceptions::fatal(frame, $name, None)
        }
        $table.$field.set_handler_fn(wrapper)
    }};
}

macro_rules! fatal_entry_diverging {
    ($table:ident.$field:ident, $name:expr) => {{
        extern "x86-interrupt" fn wrapper(frame: InterruptStackFrame) -> ! {
            exceptions::fatal(frame, $name, None)
        }
        $table.$field.set_handler_fn(wrapper)
    }};
}

macro_rules! fatal_entry_code {
    ($table:ident.$field:ident, $name:expr) => {{
        extern "x86-interrupt" fn wrapper(frame: InterruptStackFrame, code: u64) {
            exceptions::fatal(frame, $name, Some(code))
        }
        $table.$field.set_handler_fn(wrapper)
    }};
}

pub fn init() {
    let mut table = InterruptDescriptorTable::new();

    table.breakpoint.set_handler_fn(exceptions::breakpoint_handler);
    table.debug.set_handler_fn(exceptions::debug_handler);
    table.page_fault.set_handler_fn(exceptions::page_fault_handler);

    fatal_entry!(table.divide_error, exceptions::EXC_DIVIDE_ERROR);
    unsafe {
        fatal_entry!(table.non_maskable_interrupt, exceptions::EXC_NMI)
            .set_stack_index(super::gdt::IST_NMI);
        fatal_entry_diverging!(table.machine_check, exceptions::EXC_MACHINE_CHECK)
            .set_stack_index(super::gdt::IST_MACHINE_CHECK);
    }
    fatal_entry!(table.overflow, exceptions::EXC_OVERFLOW);
    fatal_entry!(table.bound_range_exceeded, exceptions::EXC_BOUND_RANGE);
    fatal_entry!(table.invalid_opcode, exceptions::EXC_INVALID_OPCODE);
    fatal_entry!(table.device_not_available, exceptions::EXC_DEVICE_NOT_AVAILABLE);
    fatal_entry!(table.x87_floating_point, exceptions::EXC_X87_FPE);
    fatal_entry!(table.simd_floating_point, exceptions::EXC_SIMD_FPE);
    fatal_entry!(table.virtualization, exceptions::EXC_VIRTUALIZATION);
    fatal_entry!(table.hv_injection_exception, exceptions::EXC_HV_INJECTION);

    fatal_entry_code!(table.invalid_tss, exceptions::EXC_INVALID_TSS);
    fatal_entry_code!(table.segment_not_present, exceptions::EXC_SEGMENT_NOT_PRESENT);
    fatal_entry_code!(table.stack_segment_fault, exceptions::EXC_STACK_SEGMENT_FAULT);
    fatal_entry_code!(table.general_protection_fault, exceptions::EXC_GPF);
    fatal_entry_code!(table.alignment_check, exceptions::EXC_ALIGNMENT_CHECK);
    fatal_entry_code!(table.cp_protection_exception, exceptions::EXC_CP_PROTECTION);
    fatal_entry_code!(table.vmm_communication_exception, exceptions::EXC_VMM_COMMUNICATION);
    fatal_entry_code!(table.security_exception, exceptions::EXC_SECURITY_EXCEPTION);

    unsafe {
        table.double_fault
            .set_handler_fn(exceptions::double_fault_handler)
            .set_stack_index(super::gdt::IST_DOUBLE_FAULT);
    }

    super::dispatch::wire(&mut table);

    unsafe {
        *IDT.lock().get() = Some(table);
    }

    let guard = IDT.lock();
    if let Some(loaded) = unsafe { (*guard.get()).as_ref() } {
        loaded.load();
    }
}

pub fn install(vector: usize) {
    let Some(handler) = dispatch::handler_of(vector) else {
        return;
    };
    without_interrupts(|| {
        let guard = IDT.lock();
        if let Some(loaded) = unsafe { (*guard.get()).as_mut() } {
            loaded[vector].set_handler_fn(handler);
        }
    });
}

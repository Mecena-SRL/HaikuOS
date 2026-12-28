//! Il servizio IA: il motore `ia/` in un processo suo, che vede solo il modello e la sua memoria.
//! Il kernel lo chiama e lui torna (`abi.rs`); ciò che sta nelle variabili statiche resta.
#![no_std]
#![no_main]
extern crate alloc;

use alloc::boxed::Box;
use core::alloc::{GlobalAlloc, Layout};
use core::arch::asm;
use core::ptr::addr_of_mut;
use haiku_ia::{chat::Da, gguf::Gguf, Chat, Model, Solo, Tokenizer};
use haiku_memcore::heap::Heap;

#[path = "../abi.rs"]
mod abi;

static mut H: Heap = Heap::new();
static mut CHAT: Option<Chat<'static, 'static>> = None;

// Un thread solo.
struct A;
unsafe impl GlobalAlloc for A {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        (*addr_of_mut!(H)).alloc(l.size(), l.align()).map_or(core::ptr::null_mut(), |a| a as *mut u8)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        (*addr_of_mut!(H)).dealloc(p as usize, l.size())
    }
}
#[global_allocator]
static GLOBAL: A = A;

fn ritorna(esito: u64) -> ! {
    // SAFETY: la trappola verso il kernel, da cui non si torna.
    unsafe { asm!("int 0x80", in("rax") abi::RITORNA, in("rdi") esito, in("rsi") 0, options(noreturn)) }
}

fn prepara(r: &abi::Richiesta) -> Option<Chat<'static, 'static>> {
    // SAFETY: le due zone che il kernel ha mappato, una volta sola, prima di ogni allocazione.
    let file: &'static [u8] = unsafe {
        (*addr_of_mut!(H)).init(abi::MEMORIA as usize, r.memoria as usize);
        core::slice::from_raw_parts(abi::MODELLO as *const u8, r.modello as usize)
    };
    let g: &'static Gguf = Box::leak(Box::new(Gguf::parse(file)?));
    let model: &'static Model = Box::leak(Box::new(Model::new(g)?));
    let tok: &'static Tokenizer = Box::leak(Box::new(Tokenizer::new(g)?));
    let mut chat = Chat::new(model, tok, "Sei l'assistente di HaikuOS. Rispondi nella lingua di chi scrive, in breve. Se non sai una cosa, dillo.", &[]);
    // ponytail: contesto fisso finché la memoria data al servizio è fissa.
    (chat.limite, chat.blocco) = (4096, 4);
    Some(chat)
}

#[no_mangle]
pub extern "C" fn _start(r: &mut abi::Richiesta) -> ! {
    // SAFETY: un thread solo, una chiamata alla volta.
    let chat = unsafe { &mut *addr_of_mut!(CHAT) };
    let esito = match r.op {
        abi::PREPARA => {
            *chat = prepara(r);
            if chat.is_some() { abi::FINE } else { abi::ROTTO }
        }
        abi::CHIEDI => match (chat, core::str::from_utf8(&r.testo[..(r.len as usize).min(abi::TESTO)])) {
            (Some(c), Ok(t)) => if c.inizia(Da::Utente, t).is_ok() { abi::ALTRO } else { abi::LUNGO },
            _ => abi::ROTTO,
        },
        abi::PASSO => match chat {
            Some(c) => {
                let mut n = 0;
                let fine = c.passo(&Solo, &mut |s| {
                    // Un passo scrive un token: sta sempre nel buffer.
                    let fit = s.len().min(abi::TESTO - n);
                    r.testo[n..n + fit].copy_from_slice(&s.as_bytes()[..fit]);
                    n += fit;
                });
                r.len = n as u64;
                if fine.is_some() { abi::FINE } else { abi::ALTRO }
            }
            None => abi::ROTTO,
        },
        _ => abi::ROTTO,
    };
    ritorna(esito)
}

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    ritorna(abi::ROTTO)
}

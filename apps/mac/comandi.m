// I comandi di AppKit come li mette insieme un programma senza file di interfaccia: scritte, bottoni, caselle, scelte, una tendina e un avviso.
// Dice sul terminale e nel titolo che cosa si preme (prova `finestra_mac` di `desk/tests/linux.rs`). Si compila come `foundation.m`; dichiariamo solo quello che serve.
#include "mac.h"
typedef signed char SI; typedef unsigned long NU; typedef long NI; typedef struct { double x, y, w, h; } R;
__attribute__((objc_root_class)) @interface NSObject { Class isa; } + (id)alloc; + (id)new; - (id)init; @end
@interface NSString : NSObject + (id)stringWithFormat:(id)f, ...; - (const char *)UTF8String; @end
@interface NSConstantString : NSString @end
@interface NSArray : NSObject + (id)arrayWithObjects:(id)o, ...; @end
@interface NSView : NSObject - (void)keyDown:(id)e; - (id)initWithFrame:(R)r; - (void)setFrame:(R)r; - (void)addSubview:(id)v; - (NI)tag; - (void)setTag:(NI)t; @end
@interface NSControl : NSView - (void)setTarget:(id)t; - (void)setAction:(SEL)a; - (void)setEnabled:(SI)e; - (NI)state; - (void)setState:(NI)s; - (void)setStringValue:(id)t; - (id)stringValue; - (void)sizeToFit; - (id)cell; - (void)setAlignment:(NU)a; @end
@interface NSButton : NSControl + (id)buttonWithTitle:(id)t target:(id)o action:(SEL)a; + (id)checkboxWithTitle:(id)t target:(id)o action:(SEL)a; + (id)radioButtonWithTitle:(id)t target:(id)o action:(SEL)a; - (id)title; - (void)setKeyEquivalent:(id)k; @end
@interface NSPopUpButton : NSButton - (id)initWithFrame:(R)r pullsDown:(SI)p; - (void)addItemsWithTitles:(id)l; - (id)titleOfSelectedItem; - (NI)indexOfSelectedItem; - (void)selectItemAtIndex:(NI)n; @end
@interface NSTextField : NSControl + (id)labelWithString:(id)t; + (id)wrappingLabelWithString:(id)t; - (void)setPlaceholderString:(id)t; @end
@interface NSWindow : NSObject - (id)initWithContentRect:(R)r styleMask:(NU)s backing:(NU)b defer:(SI)d; - (id)contentView; - (void)setTitle:(id)t; - (void)makeKeyAndOrderFront:(id)s; - (void)center; @end
@interface NSURL : NSObject - (id)path; @end
@interface NSSavePanel : NSWindow + (id)savePanel; - (void)setAllowedFileTypes:(id)t; - (NI)runModal; - (NSURL *)URL; @end
@interface NSAlert : NSObject - (void)setMessageText:(id)t; - (void)setInformativeText:(id)t; - (id)addButtonWithTitle:(id)t; - (NI)runModal; - (void)beginSheetModalForWindow:(id)w completionHandler:(void (^)(NI))b; @end
@interface NSMenuItem : NSObject + (id)separatorItem; - (void)setSubmenu:(id)m; - (void)setTarget:(id)t; - (void)setKeyEquivalentModifierMask:(NU)m; - (NI)state; - (void)setState:(NI)s; - (id)title; @end
@interface NSMenu : NSObject - (id)initWithTitle:(id)t; - (NSMenuItem *)addItemWithTitle:(id)t action:(SEL)a keyEquivalent:(id)k; - (void)addItem:(id)i; @end
@interface NSApplication : NSObject - (void)setMainMenu:(id)m; + (id)sharedApplication; - (void)run; - (void)setDelegate:(id)d; - (void)terminate:(id)s; @end
extern id NSApp;
static R r4(double x, double y, double w, double h) { R r = {x, y, w, h}; return r; }

@interface NSEvent : NSObject - (id)characters; @end
@interface Capo : NSObject { NSWindow *w; NSTextField *says; } - (void)dice:(id)t; @end
// Chi si apre dà i tasti alla prima vista che li vuole: a questa, senza un clic.
@interface Tasti : NSView { @public Capo *capo; } @end
@implementation Tasti
- (SI)acceptsFirstResponder { return 1; }
- (void)keyDown:(id)e { if (*[[e characters] UTF8String] < ' ') [super keyDown:e]; else [capo dice:[NSString stringWithFormat:@"tasto %@", [e characters]]]; }
@end
static NSMenu *dentro(NSMenu *m, id nome) { NSMenu *d = [[NSMenu alloc] initWithTitle:nome]; [[m addItemWithTitle:nome action:0 keyEquivalent:@""] setSubmenu:d]; return d; }
@implementation Capo
// Il primo menu è quello del programma: il nome glielo dà il sistema.
- (void)menu {
    NSMenu *m = [[NSMenu alloc] initWithTitle:@""], *d = dentro(m, @"");
    [[d addItemWithTitle:@"Informazioni su Comandi" action:@selector(voce:) keyEquivalent:@""] setTarget:self]; [d addItem:[NSMenuItem separatorItem]];
    [d addItemWithTitle:@"Esci da Comandi" action:@selector(terminate:) keyEquivalent:@"q"];
    d = dentro(m, @"Vista"); [[d addItemWithTitle:@"Griglia" action:@selector(voce:) keyEquivalent:@"g"] setTarget:self]; [d addItemWithTitle:@"Di nessuno" action:@selector(nessuno:) keyEquivalent:@""];
    d = dentro(d, @"Zoom"); [[d addItemWithTitle:@"Doppio" action:@selector(voce:) keyEquivalent:@"D"] setTarget:self];
    [d addItem:[NSMenuItem separatorItem]]; [[d addItemWithTitle:@"Vicino" action:@selector(voce:) keyEquivalent:@"+"] setTarget:self];
    [NSApp setMainMenu:m];
}
- (void)voce:(id)v { [v setState:![v state]]; [self dice:[NSString stringWithFormat:@"voce %@ %ld", [v title], [v state]]]; }
- (void)applicationDidFinishLaunching:(id)n {
    [self menu];
    w = [[NSWindow alloc] initWithContentRect:r4(0, 0, 460, 300) styleMask:7 backing:2 defer:0];
    [w setTitle:@"Comandi"];
    NSView *v = [w contentView];
    Tasti *k = [[Tasti alloc] initWithFrame:r4(0, 0, 1, 1)]; k->capo = self; [v addSubview:k];
    says = [NSTextField wrappingLabelWithString:@"Una scritta lunga, che va a capo da sola quando arriva in fondo alla riga e continua sotto."];
    [says setFrame:r4(20, 244, 420, 40)]; [v addSubview:says];
    id b = [NSButton checkboxWithTitle:@"Ricorda la scelta" target:self action:@selector(detto:)]; [b setFrame:r4(20, 210, 200, 22)]; [b setState:1]; [v addSubview:b];
    b = [NSButton checkboxWithTitle:@"Spenta" target:self action:@selector(detto:)]; [b setFrame:r4(240, 210, 200, 22)]; [b setEnabled:0]; [v addSubview:b];
    id names[] = { @"Piccolo", @"Medio", @"Grande" };
    for (int i = 0; i < 3; i++) { b = [NSButton radioButtonWithTitle:names[i] target:self action:@selector(detto:)]; [b setFrame:r4(20 + i * 110, 176, 100, 22)]; [b setState:i == 1]; [v addSubview:b]; }
    NSPopUpButton *p = [[NSPopUpButton alloc] initWithFrame:r4(20, 132, 200, 28) pullsDown:0];
    [p addItemsWithTitles:[NSArray arrayWithObjects:@"Disegno DXF", @"Immagine PNG", @"Documento PDF", (id)0]]; [p selectItemAtIndex:1]; [p setTarget:self]; [p setAction:@selector(scelto:)]; [v addSubview:p];
    NSTextField *t = [[NSTextField alloc] initWithFrame:r4(240, 134, 200, 24)]; [t setPlaceholderString:@"Nome del file"]; [v addSubview:t];
    b = [NSButton buttonWithTitle:@"Salva…" target:self action:@selector(salva:)]; [b setFrame:r4(135, 20, 95, 28)]; [v addSubview:b];
    b = [NSButton buttonWithTitle:@"Avviso" target:self action:@selector(avviso:)]; [b setFrame:r4(240, 20, 95, 28)]; [v addSubview:b];
    b = [NSButton buttonWithTitle:@"Fine" target:NSApp action:@selector(terminate:)]; [b setFrame:r4(345, 20, 95, 28)]; [b setKeyEquivalent:@"\r"]; [v addSubview:b];
    [w center]; [w makeKeyAndOrderFront:0]; printf("aperta\n");
}
- (void)dice:(id)t { [w setTitle:t]; printf("%s\n", [t UTF8String]); }
- (void)detto:(id)b { [self dice:[NSString stringWithFormat:@"%@ %ld", [b title], [b state]]]; }
- (void)scelto:(id)p { [self dice:[NSString stringWithFormat:@"%@ %ld", [p titleOfSelectedItem], [p indexOfSelectedItem]]]; }
- (void)salva:(id)b {
    NSSavePanel *p = [NSSavePanel savePanel]; [p setAllowedFileTypes:[NSArray arrayWithObjects:@"txt", (id)0]];
    if ([p runModal] != 1) { [self dice:@"non salvato"]; return; }
    FILE *f = fopen([[[p URL] path] UTF8String], "w"); if (f) { fputs("ciao dal Mac\n", f); fclose(f); }
    [self dice:f ? @"salvato" : @"non si scrive"];
}
- (void)avviso:(id)b {
    NSAlert *a = [NSAlert new]; [a setMessageText:@"Salvare le modifiche?"]; [a setInformativeText:@"Se non le salvi, quello che hai fatto da quando hai aperto il disegno va perso."];
    [a addButtonWithTitle:@"Salva"]; [a addButtonWithTitle:@"Annulla"]; [a addButtonWithTitle:@"Non salvare"];
    [self dice:[NSString stringWithFormat:@"avviso %ld", [a runModal]]];
}
@end
int main(void) { setvbuf(stdout, 0, 2, 0); [NSApplication sharedApplication]; [NSApp setDelegate:[Capo new]]; [NSApp run]; return 0; }

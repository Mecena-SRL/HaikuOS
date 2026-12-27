// Una finestra di AppKit scritta come la scrive un programma del Mac: vista che disegna, bottoni del puntatore, tasti, menu. Dice sul terminale
// quello che le arriva; Esc la chiude. Si compila come `foundation.m`; dichiariamo solo quello che serve.
#include "mac.h"
typedef signed char SI; typedef unsigned long NU; typedef long NI; typedef struct { double x, y; } P; typedef struct { double w, h; } S; typedef struct { P o; S s; } R;
#define IF(n, u) __attribute__((objc_root_class)) @interface n
__attribute__((objc_root_class)) @interface NSObject { Class isa; } + (id)alloc; + (id)new; - (id)init; - (void)release; - (id)autorelease; - (id)retain; @end
@interface NSString : NSObject + (id)stringWithFormat:(NSString *)f, ...; - (const char *)UTF8String; - (NU)length; - (unsigned short)characterAtIndex:(NU)i; - (void)drawAtPoint:(P)p withAttributes:(id)a; - (S)sizeWithAttributes:(id)a; @end
@interface NSConstantString : NSString @end
@interface NSDictionary : NSObject + (id)dictionaryWithObjectsAndKeys:(id)o, ...; @end
@interface NSResponder : NSObject @end
@interface NSEvent : NSResponder - (P)locationInWindow; - (NI)clickCount; - (NSString *)characters; - (unsigned short)keyCode; - (NU)modifierFlags; - (double)deltaY; @end
@interface NSView : NSResponder - (id)initWithFrame:(R)r; - (R)bounds; - (void)setNeedsDisplay:(SI)n; - (P)convertPoint:(P)p fromView:(id)v; - (id)window; - (void)addSubview:(NSView *)v; - (void)setAutoresizingMask:(NU)m; @end
@interface NSWindow : NSResponder - (id)initWithContentRect:(R)r styleMask:(NU)s backing:(NU)b defer:(SI)d; - (void)setContentView:(id)v; - (void)setTitle:(id)t; - (void)makeKeyAndOrderFront:(id)s; - (void)center; - (void)setDelegate:(id)d; - (void)makeFirstResponder:(id)r; - (void)close; - (R)frame; - (void)setAcceptsMouseMovedEvents:(SI)a; @end
@interface NSMenuItem : NSObject - (id)initWithTitle:(id)t action:(SEL)a keyEquivalent:(id)k; - (void)setSubmenu:(id)m; - (void)setTarget:(id)t; + (id)separatorItem; - (void)setState:(NI)s; - (NI)state; - (id)title; @end
@interface NSMenu : NSObject - (id)initWithTitle:(id)t; - (void)addItem:(id)i; - (id)addItemWithTitle:(id)t action:(SEL)a keyEquivalent:(id)k; @end
@interface NSApplication : NSResponder + (id)sharedApplication; - (void)run; - (void)setDelegate:(id)d; - (void)setMainMenu:(id)m; - (void)terminate:(id)s; - (void)stop:(id)s; @end
@interface NSColor : NSObject + (id)colorWithCalibratedRed:(double)r green:(double)g blue:(double)b alpha:(double)a; + (id)whiteColor; + (id)controlAccentColor; + (id)labelColor; - (void)set; - (void)setFill; - (void)setStroke; @end
@interface NSBezierPath : NSObject + (id)bezierPathWithOvalInRect:(R)r; + (id)bezierPathWithRoundedRect:(R)r xRadius:(double)x yRadius:(double)y; + (id)bezierPath; - (void)fill; - (void)stroke; - (void)setLineWidth:(double)w; - (void)moveToPoint:(P)p; - (void)lineToPoint:(P)p; - (void)curveToPoint:(P)p controlPoint1:(P)a controlPoint2:(P)b; @end
@interface NSFont : NSObject + (id)systemFontOfSize:(double)s; + (id)boldSystemFontOfSize:(double)s; + (id)userFixedPitchFontOfSize:(double)s; @end
@interface NSGradient : NSObject - (id)initWithStartingColor:(id)a endingColor:(id)b; - (void)drawInRect:(R)r angle:(double)a; @end
extern id NSFontAttributeName, NSForegroundColorAttributeName;
extern void NSRectFill(R r);
extern id NSApp;
static R r4(double x, double y, double w, double h) { R r = {{x, y}, {w, h}}; return r; }

@interface Tela : NSView { P at; NI clicks; NSString *typed; SI down, flip; } @end
@implementation Tela
- (id)initWithFrame:(R)r { self = [super initWithFrame:r]; at.x = 330; at.y = 90; typed = @"scrivi qualcosa"; return self; }
- (SI)acceptsFirstResponder { return 1; }
- (void)drawRect:(R)d {
    R b = [self bounds];
    [[NSColor whiteColor] setFill]; NSRectFill(b);
    NSGradient *g = [[NSGradient alloc] initWithStartingColor:[NSColor colorWithCalibratedRed:0.17 green:0.35 blue:0.91 alpha:1] endingColor:[NSColor colorWithCalibratedRed:0.2 green:0.78 blue:0.96 alpha:1]];
    [g drawInRect:r4(0, b.s.h - 60, b.s.w, 60) angle:0]; [g release];
    [@"Una finestra del Mac" drawAtPoint:(P){20, b.s.h - 46} withAttributes:[NSDictionary dictionaryWithObjectsAndKeys:[NSFont boldSystemFontOfSize:24], NSFontAttributeName, [NSColor whiteColor], NSForegroundColorAttributeName, (id)0]];
    [[NSColor colorWithCalibratedRed:0.79 green:0.49 blue:0.08 alpha:1] setFill]; [[NSBezierPath bezierPathWithRoundedRect:r4(20, 20, 120, 80) xRadius:14 yRadius:14] fill];
    [[NSColor colorWithCalibratedRed:0.13 green:0.56 blue:0.35 alpha:0.6] setFill]; [[NSBezierPath bezierPathWithOvalInRect:r4(90, 40, 120, 90)] fill];
    NSBezierPath *p = [NSBezierPath bezierPath]; [p moveToPoint:(P){20, 150}]; [p curveToPoint:(P){300, 150} controlPoint1:(P){110, 250} controlPoint2:(P){210, 50}]; [p setLineWidth:4]; [[NSColor controlAccentColor] setStroke]; [p stroke];
    id a = [NSDictionary dictionaryWithObjectsAndKeys:[NSFont systemFontOfSize:15], NSFontAttributeName, [NSColor labelColor], NSForegroundColorAttributeName, (id)0];
    [typed drawAtPoint:(P){20, 210} withAttributes:a];
    [[NSString stringWithFormat:@"clic %ld in %.0f, %.0f", clicks, at.x, at.y] drawAtPoint:(P){20, 240} withAttributes:a];
    [(down ? [NSColor controlAccentColor] : [NSColor labelColor]) setFill]; [[NSBezierPath bezierPathWithOvalInRect:r4(at.x - 6, at.y - 6, 12, 12)] fill];
}
- (void)mouse:(NSEvent *)e what:(const char *)w { at = [self convertPoint:[e locationInWindow] fromView:0]; clicks = [e clickCount] ? [e clickCount] : clicks; printf("%s %.0f %.0f clic %ld\n", w, at.x, at.y, [e clickCount]); [self setNeedsDisplay:1]; }
- (void)mouseDown:(NSEvent *)e { down = 1; [self mouse:e what:"giu"]; }
- (void)mouseUp:(NSEvent *)e { down = 0; [self mouse:e what:"su"]; }
- (void)mouseDragged:(NSEvent *)e { [self mouse:e what:"trascina"]; }
- (void)scrollWheel:(NSEvent *)e { printf("rotella %.1f\n", [e deltaY]); }
- (void)keyDown:(NSEvent *)e { printf("tasto %d «%s» modi %lx\n", [e keyCode], [[e characters] UTF8String], [e modifierFlags] >> 16); if ([e keyCode] == 53) { [[self window] close]; [NSApp stop:0]; return; } id t = typed; typed = [[NSString stringWithFormat:@"%@%@", [e keyCode] == 49 || [t length] < 16 ? t : (id)@"", [e characters]] retain]; [self setNeedsDisplay:1]; }
@end

@interface Capo : NSObject { NSWindow *w; } @end
@implementation Capo
- (void)applicationDidFinishLaunching:(id)n {
    NSMenu *bar = [[NSMenu alloc] initWithTitle:@""]; NSMenuItem *i;
    const char *names[] = {"Prova", "Archivio", "Vista"};
    for (int k = 0; k < 3; k++) {
        NSMenu *m = [[NSMenu alloc] initWithTitle:[NSString stringWithFormat:@"%s", names[k]]];
        if (k == 0) { [m addItemWithTitle:@"Informazioni" action:@selector(info:) keyEquivalent:@""]; [m addItem:[NSMenuItem separatorItem]]; [m addItemWithTitle:@"Esci" action:@selector(terminate:) keyEquivalent:@"q"]; }
        if (k == 1) { [m addItemWithTitle:@"Nuovo" action:@selector(nuovo:) keyEquivalent:@"n"]; [m addItemWithTitle:@"Nessuno risponde" action:@selector(nessuno:) keyEquivalent:@""]; NSMenu *s = [[NSMenu alloc] initWithTitle:@"Recenti"]; [s addItemWithTitle:@"uno.txt" action:@selector(info:) keyEquivalent:@""]; [s addItemWithTitle:@"due.txt" action:@selector(info:) keyEquivalent:@""]; i = [m addItemWithTitle:@"Recenti" action:0 keyEquivalent:@""]; [i setSubmenu:s]; }
        if (k == 2) { [m addItemWithTitle:@"Griglia" action:@selector(spunta:) keyEquivalent:@"G"]; }
        i = [[NSMenuItem alloc] initWithTitle:[NSString stringWithFormat:@"%s", names[k]] action:0 keyEquivalent:@""]; [i setSubmenu:m]; [bar addItem:i];
    }
    [NSApp setMainMenu:bar];
    w = [[NSWindow alloc] initWithContentRect:r4(0, 0, 480, 360) styleMask:15 backing:2 defer:0];
    [w setTitle:@"Prova di AppKit"]; [w setDelegate:self];
    Tela *t = [[Tela alloc] initWithFrame:r4(0, 0, 480, 360)]; [t setAutoresizingMask:18];
    [w setContentView:t]; [w makeFirstResponder:t]; [w center]; [w makeKeyAndOrderFront:0];
    R f = [w frame]; printf("aperta %.0fx%.0f\n", f.s.w, f.s.h);
}
- (void)info:(id)s { printf("voce «%s»\n", [[s title] UTF8String]); }
- (void)nuovo:(id)s { printf("voce «%s»\n", [[s title] UTF8String]); }
- (void)spunta:(id)s { [s setState:![s state]]; printf("spunta %ld\n", [s state]); }
- (void)windowDidResize:(id)n { R f = [w frame]; printf("misura %.0fx%.0f\n", f.s.w, f.s.h); }
- (void)windowDidBecomeKey:(id)n { printf("davanti\n"); }
- (void)windowDidResignKey:(id)n { printf("dietro\n"); }
- (SI)windowShouldClose:(id)s { printf("chiudi?\n"); return 1; }
- (void)applicationWillTerminate:(id)n { printf("fine\n"); }
@end
int main(void) { setvbuf(stdout, 0, 2, 0); [NSApplication sharedApplication]; [NSApp setDelegate:[Capo new]]; [NSApp run]; printf("uscita\n"); return 0; }

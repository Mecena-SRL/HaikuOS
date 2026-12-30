// `_OSC` come lo scrivono i portatili con USB4: il sistema intero (bit 18), poi l'USB4, che qui concede
// USB 3 e PCIe ma non gli schermi. Compilato con iasl.
DefinitionBlock ("", "DSDT", 2, "HAIKU", "OSC", 1)
{
    Scope (\_SB)
    {
        Name (SEEN, Zero)
        Method (_OSC, 4)
        {
            CreateDWordField (Arg3, Zero, CDW1)
            CreateDWordField (Arg3, 0x04, CDW2)
            If (LEqual (Arg0, ToUUID ("0811b06e-4a27-44f9-8d60-3cbbc22e7b48")))
            {
                Store (CDW2, SEEN)
                Return (Arg3)
            }
            If (LEqual (Arg0, ToUUID ("23a0d13a-26ab-486c-9c5f-0ffa525a575a")))
            {
                CreateDWordField (Arg3, 0x08, CDW3)
                If (LNotEqual (Arg1, One)) { Or (CDW1, 0x08, CDW1) }
                If (LNotEqual (And (SEEN, 0x00040000), 0x00040000)) { Or (CDW1, 0x02, CDW1) }
                If (And (CDW3, 0x0A)) { And (CDW3, 0x05, CDW3) Or (CDW1, 0x10, CDW1) }
                Return (Arg3)
            }
            Or (CDW1, 0x04, CDW1)
            Return (Arg3)
        }
    }
}

// Un gmux dichiarato dove non c'è, come nelle tabelle di certi Mac: il kernel deve accorgersene.
DefinitionBlock ("", "SSDT", 2, "HAIKU", "MACTEST", 1)
{
    Scope (\_SB)
    {
        Device (GMUX)
        {
            Name (_HID, EisaId ("APP000B"))
            Name (_CRS, ResourceTemplate () { IO (Decode16, 0x0700, 0x0700, 0x01, 0xFF) })
        }
    }
}

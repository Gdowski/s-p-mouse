/* nRF52840: 1 MB flash, 256 KB RAM.
 *
 * The XIAO ships with a populated flash and we fit into the application slot
 * rather than taking the whole chip, so nothing has to be erased:
 *
 *   0x00000000  MBR
 *   0x00001000  SoftDevice s140
 *   0x00027000  application  <- us, 820K
 *   0x000F4000  UF2 bootloader
 *   0x000FE000  bootloader settings
 *
 * Keeping the bootloader means both flashing routes stay available: probe-rs
 * over SWD, and double-tap RESET for UF2 drag-and-drop. The UF2 route is the
 * fallback if the two hand-soldered SWD wires ever fail.
 */
MEMORY
{
  FLASH : ORIGIN = 0x00027000, LENGTH = 820K
  RAM   : ORIGIN = 0x20000000, LENGTH = 256K
}

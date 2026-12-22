//! Bausteine für Dateiübertragung und Kompression (Phase 4a): //COMP-Huffman
//! (TNT/LinPac-kompatibel), AutoBIN-Kopfzeile mit CRC-THP und DOS-Zeit,
//! sichere Dateinamen und ZIP. Ohne Netz-I/O; nur `files` und der
//! 7plus-Sammler `sevenplus_set` greifen aufs Dateisystem zu. Phase 4b:
//! DIDADIT, YAPP und 7plus (`sevenplus`).

pub mod autobin;
pub mod didadit;
pub mod files;
pub mod huffman;
mod huffman_tables;
pub mod image;
pub mod sevenplus;
pub mod sevenplus_set;
pub mod yapp;

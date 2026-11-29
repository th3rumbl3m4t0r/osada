Excel files with VBA for tests/office28.py (OFFICE_MACROS=1), from LibreOffice's own tests
(https://git.libreoffice.org/core, MPL-2.0):

- `SimpleCopyPaste.xlsm`: sc/qa/extras/testdocuments/ (VBAProject.Module1.test copies C4:C6 and
  pastes their values at B4).
- `vba-user-function.xlsm`: sc/qa/unit/data/xlsm/ (A1 is `=MYFUNC()`, a VBA function giving 42).

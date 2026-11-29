#!/usr/bin/env python3
"""Basic, VBA and the Basic IDE in LibreOffice's WASM build (osada, Round 28).

LibreOffice turns scripting off for every WASM build (configure.ac's wasm-strip block,
the distro config's --disable-scripting). This turns it back on and makes the static
build reach the scripting components its native-code.py does not list yet."""
import re
import sys

core = sys.argv[1] if len(sys.argv) > 1 else '/w/lo-core'


def edit(path, fn):
    p = f'{core}/{path}'
    s = open(p).read()
    t = fn(s)
    if t != s:
        open(p, 'w').write(t)
        print('patched', path)
    else:
        print('unchanged', path)


# 1. configure.ac: the wasm-strip block keeps scripting as asked
def conf(s):
    a = s.index('if test "$enable_wasm_strip" = "yes"; then')
    b = s.index('\nfi\n', a)
    block = s[a:b]
    block2 = block.replace('    enable_scripting=no\n', '')
    return s[:a] + block2 + s[b:]


edit('configure.ac', conf)

# 2. native-code.py: the constructors of the scripting components a static build needs
CORE = [
    '# basctl/util/basctl.component',
    'com_sun_star_comp_basic_BasicID_get_implementation',
    '# scripting/source/dlgprov/dlgprov.component',
    'scripting_DialogProviderImpl_get_implementation',
    'scripting_DialogModelProvider_get_implementation',
    '# scripting/source/protocolhandler/protocolhandler.component',
    'scripting_ScriptProtocolHandler_get_implementation',
    '# scripting/source/stringresource/stringresource.component',
    'scripting_StringResourcePersistenceImpl_implementation',
    'scripting_StringResourceWithLocationImpl_get_implementation',
    'scripting_StringResourceWithStorageImpl_get_implementation',
    '# vbahelper/util/msforms.component',
    'ControlProviderImpl_get_implementation',
    'ScVbaUserForm_get_implementation',
]
WRITER = [
    '# sw/util/vbaswobj.component',
    'Writer_SwVbaDocument_get_implementation',
    'Writer_SwVbaEventsHelper_get_implementation',
    'Writer_SwVbaGlobals_get_implementation',
    'Writer_SwVbaWrapFormat_get_implementation',
]


def lines(items):
    out = ''
    for i in items:
        out += f'    {i}\n' if i.startswith('#') else f'    ("{i}", "#if HAVE_FEATURE_SCRIPTING"),\n'
    return out.replace('    #', '#')


def native(s):
    if 'scripting_ScriptProtocolHandler_get_implementation' in s:
        return s
    a = s.index('core_constructor_list = [\n') + len('core_constructor_list = [\n')
    s = s[:a] + lines(CORE) + s[a:]
    a = s.index('writer_constructor_list = [\n') + len('writer_constructor_list = [\n')
    s = s[:a] + lines(WRITER) + s[a:]
    return s


edit('solenv/bin/native-code.py', native)


# 3. the file system image: the Basic IDE's menus, toolbars and dialogs
def image(s):
    if 'modules/BasicIDE' in s:
        return s
    mk = open(f'{core}/basctl/UIConfig_basicide.mk').read()
    kinds = {'popupmenufiles': ('popupmenu', '.xml'), 'menubarfiles': ('menubar', '.xml'),
             'statusbarfiles': ('statusbar', '.xml'), 'toolbarfiles': ('toolbar', '.xml'),
             'uifiles': ('ui', '.ui')}
    files = []
    for m in re.finditer(r'gb_UIConfig_add_(\w+),modules/BasicIDE,\\\n(.*?)\)\)', mk, re.S):
        sub, ext = kinds[m.group(1)]
        for line in m.group(2).split('\n'):
            line = line.strip().rstrip('\\').strip()
            if line:
                files.append(f'    $(INSTROOT)/$(LIBO_SHARE_FOLDER)/config/soffice.cfg/modules/BasicIDE/{sub}/{line.split("/")[-1]}{ext} \\')
    block = '\n# osada (Round 28): the Basic IDE\nifneq ($(DISABLE_SCRIPTING),TRUE)\ngb_emscripten_fs_image_files += \\\n' + '\n'.join(files) + '\n\nendif\n'
    a = s.index('ifneq ($(ENABLE_WASM_STRIP_CHART),TRUE)')
    print(len(files), 'Basic IDE files')
    return s[:a] + block.lstrip('\n') + '\n' + s[a:]


edit('static/CustomTarget_emscripten_fs_image.mk', image)


# 4. master's slideshow without avmedia (as WASM is): a parameter renamed, not in the stub
edit('slideshow/source/engine/shapes/viewmediashape.cxx', lambda s: s.replace('            (void) rVCLDeviceParams;\n', '            (void) pDevice;\n'))


# 5. the WASM UNO bridge: its call stubs for VBA's API too (oovbaapi: ooo.vba.*, msforms), else a
#    VBA call such as Cells(r, c) fails ("cannot fill virtual function slot with signature ...")
def bridge(s):
    if 'oovbaapi' in s:
        return s
    s = s.replace("        $(call gb_UnoApi_get_target,offapi)\n\t$(call gb_Executable_get_command,wasmbridgegen)",
                  "        $(call gb_UnoApi_get_target,offapi) \\\n        $(call gb_UnoApi_get_target,oovbaapi)\n\t$(call gb_Executable_get_command,wasmbridgegen)")
    s = s.replace("+$(call gb_UnoApi_get_target,udkapi) +$(call gb_UnoApi_get_target,offapi)\n",
                  "+$(call gb_UnoApi_get_target,udkapi) +$(call gb_UnoApi_get_target,offapi) \\\n        +$(call gb_UnoApi_get_target,oovbaapi)\n")
    assert s.count('oovbaapi') == 2, s
    return s


edit('bridges/CustomTarget_gcc3_wasm.mk', bridge)


# 6. the WASM bridge says which interface member a missing call stub is for (osada's own aid)
def slotname(s):
    if 'osadaSlotOf' in s:
        return s
    helper = '''// osada: which interface member a missing vtable slot stub is for
static void const* osadaSlotOf(OStringBuffer const& sig, typelib_InterfaceTypeDescription const* type,
                               sal_Int32 i)
{
    try
    {
        return getVtableSlotFunction(std::string_view(sig));
    }
    catch (css::uno::RuntimeException& e)
    {
        throw css::uno::RuntimeException(e.Message + " ("
                                         + OUString::unacquired(&type->ppMembers[i]->pTypeName) + ")");
    }
}

unsigned char* VtableFactory::addLocalFunctions('''
    s = s.replace('unsigned char* VtableFactory::addLocalFunctions(', helper, 1)
    s = s.replace('(s++)->fn = getVtableSlotFunction(sigGetter);', '(s++)->fn = osadaSlotOf(sigGetter, type, i);')
    s = s.replace('(s++)->fn = getVtableSlotFunction(sigSetter);', '(s++)->fn = osadaSlotOf(sigSetter, type, i);')
    s = s.replace('(s++)->fn = getVtableSlotFunction(sig);', '(s++)->fn = osadaSlotOf(sig, type, i);')
    assert s.count('osadaSlotOf') == 4, s.count('osadaSlotOf')
    return s


edit('bridges/source/cpp_uno/gcc3_wasm/cpp2uno.cxx', slotname)


# 7. wasmbridgegen: the vtable slots as the bridge lays them out at run time. VtableFactory gives
#    each distinct interface of the most derived one a function offset (BaseOffset: depth first over
#    all bases) and makes a vtable block for the type's primary chain, then one for each further
#    base; computeSlotSignatures counts as if each base after the first began at 0, which differs
#    for interfaces with several bases (VBA's: ooo.vba.excel.XWorksheet::Move wanted 38_0vii).
#    Added to what it makes (more stubs, none removed).
OSADA_SLOTS = r'''
// osada: the slots as bridges' VtableFactory asks for them (see patch-scripting.py, 7)
rtl::Reference<unoidl::InterfaceTypeEntity> osadaInterface(rtl::Reference<TypeManager> const& manager,
                                                           OUString const& name)
{
    auto const ent = manager->getManager()->findEntity(name);
    if (!ent.is() || ent->getSort() != unoidl::Entity::SORT_INTERFACE_TYPE)
    {
        throw CannotDumpException("unexpected base type \"" + name + "\" in osadaInterface");
    }
    return static_cast<unoidl::InterfaceTypeEntity*>(ent.get());
}

sal_Int32 osadaLocalFunctions(unoidl::InterfaceTypeEntity const& ite)
{
    sal_Int32 n = 0;
    for (auto const& attr : ite.getDirectAttributes())
    {
        n += attr.readOnly ? 1 : 2;
    }
    return n + sal_Int32(ite.getDirectMethods().size());
}

sal_Int32 osadaOffsets(rtl::Reference<TypeManager> const& manager, OUString const& name,
                       sal_Int32 offset, std::map<OUString, sal_Int32>& offsets)
{
    if (offsets.find(name) != offsets.end())
    {
        return offset;
    }
    auto const ite = osadaInterface(manager, name);
    for (auto const& base : ite->getDirectMandatoryBases())
    {
        offset = osadaOffsets(manager, base.name, offset, offsets);
    }
    offsets.emplace(name, offset);
    return offset + osadaLocalFunctions(*ite);
}

void osadaBlocks(rtl::Reference<TypeManager> const& manager, OUString const& name, bool includePrimary,
                 std::map<OUString, sal_Int32> const& offsets, sal_Int32& blocks,
                 std::set<OString>& slotSignatures)
{
    auto const ite = osadaInterface(manager, name);
    if (includePrimary)
    {
        sal_Int32 const vtableOffset = blocks++ * 4;
        for (OUString t = name;;)
        {
            auto const ti = osadaInterface(manager, t);
            sal_Int32 f = offsets.at(t);
            for (auto const& attr : ti->getDirectAttributes())
            {
                slotSignatures.insert(computeGetterSlotSignature(manager, attr, f++, vtableOffset));
                if (!attr.readOnly)
                {
                    slotSignatures.insert(computeSetterSlotSignature(manager, attr, f++, vtableOffset));
                }
            }
            for (auto const& meth : ti->getDirectMethods())
            {
                slotSignatures.insert(computeMethodSlotSignature(manager, meth, f++, vtableOffset));
            }
            auto const& bs = ti->getDirectMandatoryBases();
            if (bs.empty())
            {
                break;
            }
            t = bs[0].name;
        }
    }
    auto const& bases = ite->getDirectMandatoryBases();
    for (std::size_t i = 0; i != bases.size(); ++i)
    {
        osadaBlocks(manager, bases[i].name, i != 0, offsets, blocks, slotSignatures);
    }
}

void osadaSlotSignatures(rtl::Reference<TypeManager> const& manager, OUString const& name,
                         std::set<OString>& slotSignatures)
{
    std::map<OUString, sal_Int32> offsets;
    osadaOffsets(manager, name, 0, offsets);
    sal_Int32 blocks = 0;
    osadaBlocks(manager, name, true, offsets, blocks, slotSignatures);
}

void appendRttiSymbolSegment('''


def generator(s):
    if 'osadaSlotSignatures' in s:
        return s
    s = s.replace('#include <set>\n', '#include <map>\n#include <set>\n', 1)
    s = s.replace('\nvoid appendRttiSymbolSegment(', OSADA_SLOTS, 1)
    a = '''                computeSlotSignatures(manager, *ite, o3tl::temporary<sal_Int32>(0),
                                      o3tl::temporary<sal_Int32>(0), slotSignatures);
'''
    assert s.count(a) == 1
    s = s.replace(a, a + '''                {
                    OUStringBuffer full;
                    for (auto const& seg : path)
                    {
                        full.append(seg + ".");
                    }
                    full.append(id);
                    osadaSlotSignatures(manager, full.makeStringAndClear(), slotSignatures);
                }
''')
    assert s.count('osadaSlotSignatures') == 2
    return s


edit('static/source/wasmbridgegen/wasmbridgegen.cxx', generator)

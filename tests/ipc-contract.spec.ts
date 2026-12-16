import { expect, test } from 'vitest'
import ts from 'typescript'
import { parse } from 'vue/compiler-sfc'
import capability from '../src-tauri/capabilities/default.json'

const sources = import.meta.glob<string>('../src/**/*.{ts,vue}', { eager: true, query: '?raw', import: 'default' })
const allowed = new Set(capability.permissions.filter(name => name.startsWith('allow-'))
  .map(name => name.slice(6).replaceAll('-', '_')))

function checkCommands(files: Record<string, string>, commands: Set<string>) {
  const scripts = new Map<string, ts.SourceFile>()
  for (const [name, source] of Object.entries(files)) {
    const path = name.endsWith('.vue') ? `${name}.ts` : name
    let text = source
    if (path !== name) {
      const { descriptor, errors } = parse(source, { filename: name })
      expect(errors, name).toEqual([])
      // Keep the original offsets and let script setup resolve imports from script.
      const blocks = [descriptor.script, descriptor.scriptSetup].filter(block => block !== null)
        .sort((a, b) => a.loc.start.offset - b.loc.start.offset)
      let end = 0
      text = ''
      for (const block of blocks) {
        text += source.slice(end, block.loc.start.offset).replace(/[^\r\n]/g, ' ') + block.content
        end = block.loc.end.offset
      }
    }
    scripts.set(path, ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true))
  }
  const options: ts.CompilerOptions = { noLib: true, noResolve: true }
  const host = ts.createCompilerHost(options)
  host.getSourceFile = name => scripts.get(name)
  const checker = ts.createProgram([...scripts.keys()], options, host).getTypeChecker()
  let calls = 0
  for (const file of scripts.values()) {
    const invokes = new Set<ts.Symbol>()
    for (const statement of file.statements) {
      if (!ts.isImportDeclaration(statement) || !ts.isStringLiteral(statement.moduleSpecifier) ||
          statement.moduleSpecifier.text !== '@tauri-apps/api/core') continue
      const bindings = statement.importClause?.namedBindings
      if (!bindings || !ts.isNamedImports(bindings)) continue
      for (const binding of bindings.elements) {
        if ((binding.propertyName ?? binding.name).text !== 'invoke') continue
        const symbol = checker.getSymbolAtLocation(binding.name)
        if (symbol) invokes.add(symbol)
      }
    }
    function visit(node: ts.Node) {
      if (ts.isCallExpression(node) && ts.isIdentifier(node.expression)) {
        const symbol = checker.getSymbolAtLocation(node.expression)
        if (symbol && invokes.has(symbol)) {
          const { line } = file.getLineAndCharacterOfPosition(node.getStart(file))
          const at = `${file.fileName.replace(/\.vue\.ts$/, '.vue')}:${line + 1}`
          const name = node.arguments[0]
          if (!name || !ts.isStringLiteralLike(name)) throw new Error(`${at}: comando IPC deve ser literal`)
          if (!commands.has(name.text)) throw new Error(`${at}: comando IPC não registrado: ${name.text}`)
          calls++
        }
      }
      ts.forEachChild(node, visit)
    }
    if (invokes.size) visit(file)
  }
  if (!calls) throw new Error('Nenhuma chamada IPC encontrada')
}

test('as chamadas IPC do frontend pertencem à capability nativa', () => checkCommands(sources, allowed))

test('confere alias e script setup, ignora homônimos e rejeita nomes desconhecidos ou dinâmicos', () => {
  const fixture = (call: string) => ({ 'Tela.vue': `<script lang="ts">
import { invoke as native } from '@tauri-apps/api/core'
function other(native: (name: string) => void) { native('não é IPC') }
</script>
<script setup lang="ts">
// native('comentário')
${call}
</script>` })
  const names = new Set(['edition'])
  checkCommands(fixture("native<string>('edition')"), names)
  expect(() => checkCommands(fixture("native('ausente')"), names)).toThrow('Tela.vue:7: comando IPC não registrado: ausente')
  expect(() => checkCommands(fixture('native(command)'), names)).toThrow('Tela.vue:7: comando IPC deve ser literal')
})

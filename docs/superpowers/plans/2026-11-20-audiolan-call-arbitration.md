# Audiolan — arbitragem de chamadas concorrentes

**Meta:** aceitar um único cliente por sala; encerrar imediatamente qualquer tentativa concorrente.

**Spec:** `docs/superpowers/specs/2026-11-20-audiolan-call-arbitration-design.md`

## Tarefas
1. No servidor, enviar `BYE` a `HELLO` válido vindo de um segundo endereço, mantendo o par já aceito.
2. No cliente, interpretar `BYE` antes do handshake como recusa e encerrar o worker sem retry automático.
3. Na GUI, limpar estado de conexão e mostrar o motivo de encerramento sem acionar reconexão.
4. Registrar a regra em `AGENTS.md`; formatar, compilar `audiolan` e verificar o diff.

## Limites
Sem dependências, sem mudanças de mídia/rede além da arbitragem, e sem suíte de testes.

## Estado

- [x] Primeiro HELLO válido mantém o par; HELLOs concorrentes recebem BYE.
- [x] Cliente interpreta BYE pré-handshake como recusa terminal e encerra a tentativa sem retry automático.
- [x] GUI exibe o motivo encerrado, limpa o aviso ao iniciar nova busca e mantém a janela responsiva.
- [x] Regra registrada em AGENTS.md; rustfmt, cargo build -p audiolan e diff check passaram.
- [ ] Teste de rede concorrente não executado conforme limite da tarefa.

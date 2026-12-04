# Audiolan voice player implementation plan

> **For agentic workers:** Use superpowers:subagent-driven-development. Steps use checkboxes for tracking.

**Goal:** Evoluir a interface aprovada para um player de voz com entrada e saída distintas, navegação direta e teste local de áudio.

**Architecture:** O estado continua em `App`. O player desenha os níveis medidos pelo áudio existente. Um worker separado pode abrir os dispositivos para teste local durante a descoberta. A camada de foco usa o estado da tela para oferecer ações válidas pelo teclado.

**Tech stack:** Rust, iced 0.13, CPAL, Tokio.

**Spec:** Proposta aprovada na conversa de 30 de novembro, como evolução de `../specs/2026-11-19-audiolan-player-portatil-design.md`.

## Global constraints

O aceite permanece explícito e cada chamada começa com o microfone mudo. O teste de áudio só abre o microfone após ação explícita e não grava nem transmite. Windows usa os dispositivos padrão. Linux usa as seleções da interface. A janela mini continua sendo a janela principal.

## Tasks

- [x] Atualizar `layout.rs` com descoberta, visor de dois sinais, controles, qualidade e ação para falha de áudio. Usar dados reais e manter as páginas avançadas.
- [x] Adicionar `preview.rs` e `audio_check.rs` com medidor, tom curto e cancelamento. Verificar término e mensagens atrasadas.
- [x] Adicionar `keyboard_controls.rs` para a operação dos controles essenciais por teclado. Verificar o foco ao mudar de tela ou abrir a digitação de IP.
- [x] Integrar `app/src/lib.rs`, incluindo modo mini, histórico dos níveis e redução de movimento. Rodar a suíte do workspace e verificar as compilações Linux e Windows.

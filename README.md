# Audiolan

**Chamadas de voz diretas entre dois computadores na mesma rede local.** Abra o mesmo aplicativo nos dois lados, crie uma sala em um deles e conecte pelo nome do computador ou pelo IP. As chamadas funcionam sem conta, sem internet e sem gravar áudio.

[Primeira chamada](#primeira-chamada) · [Funcionalidades](#funcionalidades) · [Capturas](#capturas) · [Compilação](#compilação) · [Atualizações](#atualizações-pelo-github) · [Solução de problemas](#solução-de-problemas)

![Janela de chamada do Audiolan com níveis de entrada e saída, controles de microfone e volume e botão de encerramento](docs/screenshots/chamada.png)

## Primeira chamada

Baixe o binário da sua plataforma nas [Releases do GitHub](https://github.com/cesarfilho/audiolan/releases). No Linux, dê permissão de execução com `chmod +x audiolan-linux-x86_64` e abra o arquivo. No Windows, abra `audiolan-windows-x86_64.exe`. Para gerar os executáveis a partir do código, siga a seção de [compilação](#compilação).

1. Abra o **Audiolan** nos dois computadores conectados à mesma rede local.
2. No primeiro, clique em **Criar chamada**. Quando a sala estiver disponível, o app mostra o IP que pode ser copiado.
3. No segundo, selecione **Conectar** ao lado do nome do primeiro computador. Se a sala não aparecer, escolha **Conectar por IP** e informe o IPv4 da sala.
4. No primeiro computador, confira o IP do chamador e clique em **Aceitar chamada**.
5. Clique em **Ativar microfone** em cada lado que quiser falar. Cada chamada começa com os dois microfones mudos.

Para conferir os dispositivos antes de conectar, use **Testar áudio** na tela de chamadas ou em **Ajustes**, quando o áudio estiver livre. O teste mede a entrada e toca um tom curto na saída. Tudo acontece no próprio computador.

## Funcionalidades

| Área | O que está disponível |
| --- | --- |
| Chamadas | Voz bidirecional em tempo real entre dois computadores, aceite explícito, descoberta por nome com mDNS e conexão manual por IPv4. |
| Controles da chamada | Microfone, volume de saída, duração, encerramento e medidores separados para entrada e saída. |
| Modo mini | Janela compacta com estado da chamada, microfone, volume, encerramento e botão para expandir. A exibição sobre outras janelas depende do sistema e do compositor. |
| Analisador | Nível RMS em dBFS e espectros FFT de entrada e saída. A fase relativa aparece quando existe uma referência válida. |
| Ajustes de voz | Ganho do microfone, equalizador de cinco bandas, gate de ruído, compressor, presença e presets. Os efeitos começam desligados. |
| Diagnóstico | Qualidade da rede, RTT, jitter e perda de pacotes quando há amostras suficientes. O diagnóstico também ajuda a investigar problemas de descoberta. |
| Histórico | Registra o par e o resultado da tentativa durante a sessão do aplicativo. |
| Acessibilidade | Tema claro ou escuro conforme o sistema, opção de movimento reduzido, foco visível e operação por teclado. |

Cada instância participa de uma chamada por vez. Uma queda inesperada retoma a busca ou reabre a sala após uma breve pausa. Quando alguém encerra voluntariamente, a sessão termina nos dois lados.

### Atalhos

| Tecla | Ação |
| --- | --- |
| `Tab` ou `Shift+Tab` | Avançar ou voltar entre controles. |
| `Enter` ou `Espaço` | Acionar o botão em foco. |
| Setas | Ajustar volume, ganho, banda do equalizador ou dispositivo em foco. |
| `Esc` | Expandir o modo mini, voltar à chamada ou fechar o painel aberto, conforme a tela. |

## Capturas

Capturas do aplicativo em Linux. As telas de chamada usam uma rede de teste.

| Descoberta por nome | Aceite de chamada |
| --- | --- |
| ![Lista de salas com o computador estudio encontrado na rede de teste](docs/screenshots/descoberta.png) | ![Solicitação de chamada com o IP do chamador e botões Aceitar e Recusar](docs/screenshots/solicitacao.png) |

| Modo mini | Analisador de áudio |
| --- | --- |
| ![Player compacto com microfone mudo, volume e botão Encerrar](docs/screenshots/modo-mini.png) | ![Analisador com gráficos de entrada e saída, RMS e ajustes de nível](docs/screenshots/analisador.png) |

<details>
<summary>Equalizador no tema claro</summary>

![Equalizador de cinco bandas na interface em tema claro](docs/screenshots/equalizador-claro.png)

</details>

O [protótipo Signal](docs/prototipos/audiolan-console.html) documenta a origem do desenho do player compacto com dados de demonstração.

## Compilação

### Linux

Use uma versão estável recente do Rust com Cargo. O build usa `pkg-config`, ALSA, PipeWire, libclang e Opus. CMake é necessário caso o Opus seja compilado a partir do código vendorizado.

No Arch Linux ou Omarchy, instale as dependências de compilação:

```sh
sudo pacman -S --needed base-devel pkgconf alsa-lib pipewire clang cmake opus
```

Na raiz do projeto, compile e execute:

```sh
cargo build --locked --release --workspace
./target/release/audiolan
```

O PipeWire é preferido quando disponível, com ALSA como alternativa. A seleção em **Ajustes** passa a valer na próxima chamada.

### Windows

O aplicativo usa WASAPI e abre os dispositivos padrão de entrada e saída do Windows a cada chamada. O fluxo de geração documentado usa Linux com `cargo-xwin` para compilar o executável x86-64 com MSVC:

```sh
cargo install --locked cargo-xwin
bash scripts/build-windows.sh
```

No Arch Linux ou Omarchy, o script requer `clang`, `cmake`, `ninja`, `lld` e `llvm`. O executável fica em `target/x86_64-pc-windows-msvc/release/audiolan.exe`. O build cruzado verifica compilação e link. A validação de áudio, descoberta e integração com janelas é feita no Windows.

## Atualizações pelo GitHub

O Audiolan consulta a última release estável pública do projeto no GitHub ao abrir e depois a cada 30 minutos. Para procurar na hora, vá a **Ajustes → Atualizações pelo GitHub → Verificar agora**.

1. Quando uma versão mais nova estiver disponível para sua plataforma, clique em **Atualizar e reabrir** fora de uma chamada.
2. O aplicativo baixa o binário por HTTPS e confere o tamanho e o SHA-256 informados pelo GitHub.
3. Após a instalação, o executável anterior fica na mesma pasta com o sufixo `.anterior` no Linux ou `.anterior.exe` no Windows.

A consulta e o download usam internet. Para instalar, execute o Audiolan de uma pasta em que sua conta tenha permissão de gravação e use um binário de release de até **128 MiB**. Se sua instalação anterior buscava atualizações pela LAN, baixe manualmente a primeira versão com o atualizador do GitHub.

Os nomes dos binários e o processo de publicação estão no [guia de releases](releases/README.md).

## Rede e privacidade

| Uso | Transporte |
| --- | --- |
| Descoberta de salas | mDNS multicast na rede local |
| Chamadas, sinalização e áudio | UDP `47823` no computador que cria a sala, com Opus mono a 48 kHz |
| Atualizações | HTTPS nas Releases do GitHub |

As chamadas são diretas, sem gravação, chat ou salas de grupo. O histórico existe em memória enquanto o aplicativo está aberto. O tráfego de chamada usa UDP **sem criptografia e sem autenticação de identidade**. Use o Audiolan em redes locais de confiança. A consulta ao GitHub é independente das chamadas.

## Solução de problemas

| Sintoma | O que conferir |
| --- | --- |
| A sala do outro computador não aparece | Confirme que ele clicou em **Criar chamada** e que ambos estão na mesma rede. Redes de convidados podem bloquear a comunicação entre computadores. Use **Conectar por IP** se apenas a descoberta mDNS estiver bloqueada. |
| A conexão por IP falha | Confira o IPv4 exibido no computador que criou a sala e a liberação do UDP `47823` no firewall desse computador. |
| A chamada conecta sem voz | Confira se o microfone foi ativado em cada lado e se o volume de saída está acima de zero. Use **Testar áudio** fora da chamada. |
| A interface mostra **Áudio indisponível** | Clique em **Encerrar e ajustar áudio**. No Linux, revise a seleção em **Ajustes**. No Windows, revise os dispositivos padrão do sistema. |
| A atualização não aparece | Confira a conexão com a internet e se a última release pública estável tem uma versão superior, o binário da sua plataforma e o SHA-256 informado pelo GitHub. |

## Arquitetura

O workspace Rust tem um executável para os dois papéis da chamada.

| Crate | Responsabilidade |
| --- | --- |
| [`audiolan`](crates/audiolan) | Ponto de entrada do aplicativo. |
| [`audiolan-app`](crates/app) | Interface com iced, estado da chamada, diagnóstico e controles de áudio. |
| [`audiolan-net`](crates/net) | Descoberta mDNS, handshake e transporte UDP em um worker Tokio. |
| [`audiolan-audio`](crates/audio) | Dispositivos CPAL, Opus, buffer de jitter, medidores, FFT e processamento de voz. |
| [`audiolan-proto`](crates/proto) | Formato dos datagramas e mensagens entre os computadores. |
| [`audiolan-update`](crates/update) | Consulta às Releases do GitHub, verificação do download, instalação e reinício. |

As decisões de produto ficam em [AGENTS.md](AGENTS.md).

## Testes

```sh
cargo fmt --all -- --check
cargo test --locked --workspace
```

Os testes de integração com a rede local precisam de multicast mDNS e das portas do Audiolan disponíveis. Rode as suítes separadamente:

```sh
cargo test --locked -p audiolan-net -- --ignored --test-threads=1
cargo test --locked -p audiolan-app -- --ignored --test-threads=1
```

Para testar captura e reprodução, disponibilize dispositivos de áudio e execute:

```sh
cargo test --locked -p audiolan-audio -- --ignored --test-threads=1
```

## Licença

O Audiolan é distribuído sob a [licença MIT](LICENSE).

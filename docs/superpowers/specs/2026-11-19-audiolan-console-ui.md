# Audiolan — Aplicação de voz intuitiva com áudio avançado

## Objetivo

Fazer da GUI do Audiolan uma aplicação desktop moderna e fácil de usar para encontrar computadores com o serviço Audiolan ativo na mesma rede, conectar a um deles e conversar em full-duplex com headset.

## Fluxo principal

- A tela inicial mostra os computadores que anunciam o serviço Audiolan na rede local, seu nome e se estão disponíveis.
- O usuário escolhe um computador e inicia uma chamada direta. A lista pode conter vários serviços, mas cada instância conecta a somente um par por vez.
- A mesma GUI funciona nos dois binários: o cliente escolhe um servidor descoberto; o servidor mostra que seu serviço local está ativo e aguarda um cliente. O papel vem do binário, sem seletor de papel na tela.
- Durante a chamada, o par conectado, o estado e o tempo de sessão ficam claros.

## Controles básicos

- Mudo do microfone, com estado e ação legíveis.
- Ganho de entrada e volume de saída separados, com valores numéricos e sliders acessíveis.
- Desconectar sempre fácil de encontrar.
- Os controles básicos ficam visíveis sem abrir a área avançada.
- Um botão abre a **mini janela flutuante**, sempre no topo das demais janelas, com o nome do par, estado da chamada, mudo do microfone e volume de saída. Os dois controles permanecem sincronizados com a janela principal; a mini janela não duplica equalizador nem ajustes avançados.

## Qualidade da rede

- Durante a chamada, apresentar um estado simples (**Muito boa**, **Estável** ou **Instável**) junto de latência de ida e volta (RTT), jitter de chegada e perda de pacotes de áudio recebidos.
- As medições usam uma janela móvel curta para não saltarem a cada pacote. RTT vem de ping/pong com nonce; jitter e perda vêm dos timestamps de chegada e da sequência dos pacotes de áudio.
- A leitura descreve a conexão observada por esta instância; não interrompe nem ajusta o áudio automaticamente. Perda/jitter são métricas da direção recebida; a RTT ajuda a dar contexto ao caminho completo.
- Referência inicial para o rótulo: Muito boa quando RTT <50 ms, jitter <20 ms e perda <1%; Estável quando RTT <150 ms, jitter <50 ms e perda <3%; caso contrário, Instável. Continuar a chamada mesmo em estado Instável e manter os valores visíveis.
- Sem dados suficientes ou fora de chamada, mostrar “Aguardando dados” ou “Sem conexão”, em vez de números inventados.

## Áudio avançado

- Uma área recolhível mantém ferramentas técnicas fora do fluxo principal.
- **Analisador:** FFT com escala de frequência, amplitude RMS em dBFS e leitura de fase do sinal analisado. Como o transporte de voz é mono, a fase representa a componente analisada e não correlação entre canais estéreo.
- **Equalizador:** equalizador de cinco bandas aplicado ao microfone antes de codificar Opus.
- **Efeitos de voz:** controles opcionais de gate de ruído, compressor e realce de presença, com presets Natural, Clara e Broadcast. O processamento ocorre localmente antes do envio, sem supressão neural ou efeitos de pitch nesta primeira versão.
- Os dados do analisador vêm do áudio real, são somente leitura e não são gravados.

## Aparência e tema

- Interface de software moderna, sem metáfora de painel físico, equipamento ou mixer.
- A aparência acompanha a preferência clara/escura do sistema em Linux e Windows, inclusive mudanças enquanto o app está aberto.
- Fundo, superfícies, texto, acento e estados semânticos usam contraste apropriado ao modo atual; indisponibilidade da preferência cai no modo escuro.
- Hierarquia clara, espaçamento consistente, controles com foco e alvos confortáveis. Estados não dependem somente de cor.
- A janela mini mantém a aparência do sistema, pode ser reposicionada e permanece no topo enquanto estiver aberta; fechar a mini janela não encerra a chamada.

## Limites e arquitetura preservada

- Continua uma chamada direta de um servidor para um cliente; uma instância não aceita múltiplos participantes.
- Mantém mDNS, UDP, Opus a 48 kHz, CPAL, Tokio e a GUI iced.
- Captura e saída de áudio permanecem fora do loop da GUI; análise e efeitos não podem bloquear a interface nem fazer trabalho pesado ou logging nos callbacks de CPAL.
- Sem gravação, chat ou dependência de internet.

## Critérios de aceite

1. O cliente lista, atualiza e seleciona serviços Audiolan ativos encontrados via mDNS; conecta a somente um por vez.
2. O servidor identifica que o serviço local está ativo e mostra que aguarda um cliente.
3. Mudo, ganho de microfone, volume de saída e desconexão funcionam sem esconder o estado da chamada.
4. FFT, amplitude RMS, fase, equalizador e efeitos refletem/aplicam dados no pipeline de áudio real; ao fechar/desconectar, não deixam streams ou tarefas ativos.
5. RTT, jitter e perda são atualizados durante a chamada, identificam falta de amostras e não encerram a sessão nem alteram o áudio automaticamente.
6. A mini janela fica no topo, permite mudo e volume de saída, compartilha estado com a janela principal e pode ser fechada sem derrubar a chamada.
7. Descoberta, áudio full-duplex e controles permanecem responsivos na janela mínima e com os temas claro e escuro.
8. Build e testes do workspace passam; testes que dependem de mDNS/dispositivos continuam explicitamente ignorados no CI comum.

## Plataforma inicial

- Priorizar Linux compatível com Omarchy, seguindo o tema do sistema e empacotamento apropriado para o ambiente Arch/Wayland.
- Manter a arquitetura portátil para Windows 11. Build cruzado a partir do Linux pode ser avaliado separadamente; validação de áudio e janela always-on-top precisa ocorrer também em Windows real.

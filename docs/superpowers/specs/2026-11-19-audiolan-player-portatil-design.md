# Audiolan — direção visual de player portátil

## Intenção

Aplicar ao Audiolan o modelo visual 2 da galeria (`2026-11-19-audiolan-5-modelos-visuais.html`): uma interface inspirada em players MP3 portáteis, com foco em voz e conversa pela LAN. A proposta responde ao feedback de que a interface anterior ficou aquém do protótipo aprovado.

## Objetivos

- Tornar o estado da chamada e o áudio recebido/enviado o foco visual central.
- Mostrar computadores descobertos, qualidade da rede, mute e volume sem esconder as ações principais.
- Preservar o acesso a FFT, amplitude, fase, equalizador e efeitos de voz.
- Reutilizar a direção do player compacto também no mini controle, com os mesmos estados e controles básicos.
- Continuar acompanhando o tema do sistema operacional, preservando o caráter visual do modelo escolhido nas variantes clara e escura.

## Fora de escopo

- Trocar Rust, `iced`, CPAL, Opus, UDP, mDNS ou o protocolo atual.
- Alterar o fluxo de criar chamada/conectar, a topologia de um par ou o comportamento de áudio.
- Implementar novos recursos de processamento de voz ou rede.

## Abordagens consideradas

1. **Adaptar o modelo 2 à GUI `iced` existente (escolhida):** preserva workers, estado de chamada, engine de áudio e mini controle; limita o trabalho à apresentação e às mensagens visuais necessárias.
2. Recriar o visual em HTML/WebView dentro do app: aproxima mais literalmente a prévia HTML, mas adiciona outro runtime de UI e aumenta o risco de divergência entre estado nativo, áudio e controles.
3. Manter a GUI atual e apenas trocar cores/ícones: mexe pouco, mas não resolve a diferença de hierarquia e composição apontada pelo usuário.

## Direção aprovada

- **Composição:** conteúdo principal com identidade de tela OLED de player portátil, waveform de voz, estado da conexão e controles de chamada; lista de computadores e métricas LAN em uma coluna lateral no desktop.
- **Ação principal:** antes da chamada, selecionar um computador e conectar ou criar uma chamada; durante a chamada, exibir o nome do peer e trocar a ação principal por encerrar.
- **Controles:** botão claro e grande de mute, controle de saída sempre visível e microfone/ganho local coerentes com as funções atuais.
- **Rede:** computadores encontrados, estado do serviço, latência, jitter e perda de pacotes apresentados junto à seleção/conexão.
- **Áudio avançado:** manter FFT, amplitude, fase, equalizador e efeitos na área avançada já existente; o acesso deve ser fácil de localizar, mas não competir com os controles básicos.
- **Modo mini:** a janela principal se transforma em um controle compacto com estado da chamada, mute, volume e ação para expandir; não abre uma segunda janela nem tenta comprimir a lista completa e o analisador.
- **Tema:** usar modo claro/escuro e cor de destaque do sistema já disponíveis; a cor de destaque deve manter contraste legível em cada modo.
- **Responsividade:** reorganizar a coluna de computadores abaixo do player quando a largura não comportar duas colunas.

## Limites de fidelidade

A prévia HTML usa valores de demonstração. A implementação deve manter os dados reais e a lógica atual do Audiolan; não transformar números estáticos da prévia em métricas de runtime.

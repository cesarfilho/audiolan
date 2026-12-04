# Audiolan — desempate de chamadas concorrentes

## Intenção
Quando mais de um cliente tenta entrar na mesma sala, manter apenas a primeira conexão aceita. O servidor conserva esse par; chamadas concorrentes posteriores são encerradas imediatamente.

## Regra aprovada
- O primeiro `HELLO` válido recebido fixa o par da sessão e torna essa instância o servidor da chamada.
- `HELLO` de outro endereço UDP recebe `BYE`.
- O cliente que recebe `BYE` antes do handshake conclui a tentativa como recusada e não agenda reconexão automática.
- O limite continua sendo um servidor e um cliente, ambos full-duplex.

## Abordagens
1. Reutilizar `BYE` (escolhida): é entendido pelos clientes existentes e evita um novo tipo de pacote. O cliente atual diferencia `BYE` pré-handshake e reporta recusa terminal; chamadas já conectadas continuam tratando `BYE` como encerramento normal.
2. Adicionar pacote `BUSY`: deixa a intenção explícita, mas exige atualizar o decoder e coordenar versão do protocolo.
3. Eleição entre dois servidores: não se aplica à regra aprovada; ambos os lados não podem aceitar `HELLO` se só estiverem anunciando salas.

## Limites
Sem mudar transporte, codec, porta ou full-duplex. Não criar fan-out: servidor continua com um único par. A recusa deve parar a chamada concorrente sem bloquear UI e sem disparar retry automático.

## Verificação
Compilar o pacote principal, formatar e verificar o diff. Não executar testes nesta tarefa.

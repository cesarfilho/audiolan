# Releases do Audiolan

O aplicativo consulta a última release estável pública de [cesarfilho/audiolan](https://github.com/cesarfilho/audiolan/releases). Só instala uma versão superior à que está em execução. A tag e a versão compilada precisam corresponder.

| Plataforma | Nome do arquivo nas Releases |
| --- | --- |
| Linux x86-64 | `audiolan-linux-x86_64` |
| Windows x86-64 | `audiolan-windows-x86_64.exe` |

Publique os binários como arquivos individuais. O cliente usa o tamanho e o SHA-256 que o GitHub informa nos metadados de cada arquivo. O limite é de 128 MiB por binário.

## Preparar os binários

1. Defina em `Cargo.toml` a versão do workspace. Por exemplo, use `0.3.1` para a tag `v0.3.1`. Atualize `Cargo.lock` e verifique o build com `--locked`.
2. Na raiz do projeto, compile os dois executáveis e copie-os com os nomes esperados. Guarde os artefatos em `releases/github/<tag>/` para preparar a publicação.

```sh
tag=v0.3.1
destino="releases/github/$tag"

cargo build --locked --release -p audiolan
bash scripts/build-windows.sh

install -Dm755 target/release/audiolan "$destino/audiolan-linux-x86_64"
install -Dm755 target/x86_64-pc-windows-msvc/release/audiolan.exe \
  "$destino/audiolan-windows-x86_64.exe"
```

## Publicar no GitHub

Crie a tag no commit que gerou os executáveis e disponibilize a tag no GitHub. Em **Releases**, crie uma release estável, anexe os dois binários e marque-a como a mais recente. Com a tag já disponível no GitHub, o equivalente pela CLI é:

```sh
gh release create "$tag" \
  "$destino/audiolan-linux-x86_64" \
  "$destino/audiolan-windows-x86_64.exe" \
  --repo cesarfilho/audiolan --verify-tag --latest --generate-notes
```

Antes de divulgar, abra o Audiolan com uma versão anterior que já consulte o GitHub. Em **Ajustes → Atualizações pelo GitHub**, clique em **Verificar agora** e confirme se o aplicativo oferece o binário da plataforma correta. A instalação deixa o binário anterior na mesma pasta com o sufixo `.anterior` ou `.anterior.exe`.

Quem usa um binário que ainda consultava a LAN precisa baixar manualmente a primeira versão com o atualizador do GitHub. As próximas versões públicas podem ser instaladas diretamente no aplicativo.

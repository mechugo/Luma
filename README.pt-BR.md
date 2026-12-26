# Luma

[English](README.md) · **Português**

![Luma: a janela principal e o painel da bandeja](docs/screenshots/hero.png)

Um aplicativo leve para Windows que controla sua lâmpada inteligente **pela bandeja**, sem pegar o celular.
Feito para a **Smart Lâmpada Wi-Fi RGB+ Positivo**, e também funciona com outras lâmpadas coloridas **Tuya**. Escrito em **Rust** (Tauri 2).

**[Baixar a última versão](https://github.com/mechugo/Luma/releases/latest)** · Windows 10/11, 64 bits · grátis

## O que ele faz

![As abas Branco, Cenas, Minhas e Horários](docs/screenshots/tabs.png)

- **A um clique do relógio.** Clique esquerdo no ícone da bandeja abre um painel com suas luzes, brilho e liga/desliga. Clique direito abre um menu com todas as predefinições.
- **Cor, branco e cenas.** Roda de cor, branco de 2700 K a 6500 K e 10 cenas animadas pela própria lâmpada.
- **Minhas luzes.** Salve a luz que você gosta, renomeie e arraste para reordenar.
- **Horários.** Escolha a cor de cada parte do dia. Se a lâmpada estiver apagada, a cor muda quando ela acender: o Luma nunca liga a lâmpada sozinho.
- **Controle local.** O Luma fala direto com a lâmpada pelo Wi-Fi. A nuvem é só o plano B.
- **Discreto.** Fechar a janela deixa o Luma na bandeja, e ele pode iniciar com o Windows.
- **10 idiomas**, com troca nas configurações.

## Instalar

1. Baixe `Luma_x.y.z_x64-setup.exe` na [última versão](https://github.com/mechugo/Luma/releases/latest).
2. Abra e siga os passos.

Não quer instalar? Baixe `Luma.exe` e é só abrir.

Se o Windows mostrar "O Windows protegeu o computador", clique em **Mais informações › Executar assim mesmo**.

## Conectar a lâmpada

A lâmpada já precisa estar no Wi-Fi, e o PC na mesma rede.

- **Lâmpada Positivo:** clique na engrenagem e entre com o e-mail e a senha do app *Positivo Casa Inteligente*. O Luma acha a lâmpada e a chave local sozinho.
- **Outras lâmpadas Tuya:** clique na engrenagem, abra **Manual** e digite o ID e a chave local. Um jeito de conseguir é o [assistente do tinytuya](https://github.com/jasonacox/tinytuya#setup-wizard---getting-local-keys).

## Privacidade

Não há telemetria, e sua senha nunca é salva. As configurações, a chave da lâmpada e a sessão da conta ficam só no seu PC, em `%APPDATA%\Luma`. Não compartilhe essa pasta.

Atalhos, como compilar e créditos estão no [README em inglês](README.md).

Projeto não oficial, sem vínculo com a Positivo ou a Tuya. Feito por [@hugoeditor_](https://x.com/hugoeditor_).

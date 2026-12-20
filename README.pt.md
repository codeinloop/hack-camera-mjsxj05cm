# hack-camera-mjsxj05cm

> De-cloud da **Xiaomi MJSXJ05CM** (id interno `chuangmi.camera.ipc019`) via UART: backup
> completo → rootfs com telnet na LAN → RTSP local, sem nuvem da Xiaomi. Replicável, passo a passo.
>
> 🇬🇧 **English version: [README.md](README.md)**

Guia **interno da CodeInLoop** pra um colega chegar no **mesmo resultado da nossa câmera‑cobaia**
e pro time avaliar **se vale a pena a rota de solda** numa frota. Aqui está o *método* e as
*nossas ferramentas* — **nenhum firmware da Xiaomi é distribuído** (ver [NOTICE.md](NOTICE.md)).

## ⚠️ Leia primeiro — o risco que você aceita
Solda + gravação de firmware num hardware seu. Ao seguir, você aceita:

| Risco | Por quê | Mitigação |
|---|---|---|
| **Brick** (não liga) | gravação ruim em KERNEL/ROOTFS | faça o **backup completo verificado ANTES** (passo 3); recupera com gravador SPI (passo 9) |
| **Flash/UART morta** | **mandar 5 V** numa linha de 3,3 V | adaptador UART em **3,3 V**, nunca 5 V no TX/RX |
| **Dano na placa** | calor / solda em ponte | ferro em baixa temp, ou use o **jig sem solda** (`hardware/jig`) |
| **Perde garantia** | você mexeu no firmware | esperado; são *seus* aparelhos |
| **Perde funções de nuvem** | de-cloud remove o app/nuvem Mi | é o objetivo — controle fica local (RTSP + `camapi`) |

**Não existe primeiro-root por software (sem abrir)** neste modelo — os três canais (DFU por SD,
OTA da nuvem, miIO na LAN) são assinados/fechados criptograficamente. **UART é o único caminho
de primeiro root.** É justamente isso que o time vai avaliar.

## Hardware alvo
| | |
|---|---|
| Modelo | Xiaomi MJSXJ05CM (IPC019), fw `4.3.9_0445` |
| SoC | SigmaStar **SSC323**, ARMv7, uClibc, kernel 4.9.84 |
| Flash | 16 MiB SPI NOR |
| UART | **115200 8N1, 3,3 V**; prompt do U-Boot `SigmaStar #` |

**Layout da flash (MTD):** `BOOT 0x0` · `KERNEL 0x50000` · `ROOTFS 0x250000` (squashfs, span `0x760000`) · `DATA 0x9b0000` (jffs2, gravável) · `CONFIG 0xfe0000` · `FACTORY 0xff0000`. Só mexemos em **ROOTFS**.

## O que você ganha
- Root por **telnet na LAN** (busybox `telnetd`, root, sem senha).
- **De-cloud**: daemons da nuvem Mi mantidos desligados; a câmera nunca liga pra casa.
- **RTSP local** `rtsp://<CAMERA_IP>:8554/mainstream`, puxado pelo MediaMTX/go2rtc na sua LAN.
- `camapi`: uma API HTTP minúscula na câmera (relógio, modo noturno, PTZ, bitrate, status).

## O método (leitura de 10 min): [docs/pt/tutorial.md](docs/pt/tutorial.md)
0. Materiais → 1. Soldar/encaixar UART → 2. Chegar no U-Boot → **3. Backup completo (obrigatório)**
→ 4. Gerar o rootfs com telnet (a receita) → 5. Gravar o ROOTFS → 6. Boot & telnet → 7. Tornar
persistente & de-cloud → 8. Stream pro seu homelab → 9. Recuperação / desbrick.

## Mapa do repo
| Caminho | O que é |
|---|---|
| `docs/en`, `docs/pt` | o tutorial (English / Português) |
| `docs/camera-control-spec.md` | referência da arquitetura câmera ↔ homelab (PT) |
| `tools/` | scripts de UART/flash (PowerShell) + receita de build do rootfs (bash/WSL) |
| `camapi/` | nosso tool Rust de controle HTTP (fonte) |
| `overlay/` | puxa o RTSP pro MediaMTX/go2rtc + queima um logo downstream |
| `hardware/jig/` | suporte UART sem solda, imprimível em 3D |

> **Placeholders:** os scripts/configs usam `<CAMERA_IP>`, `<HOMELAB_IP>`, `<GATEWAY>`,
> `<LAN_SUBNET>`, `$REPO`/`%REPO%`. Troque pelos seus valores. Não há IPs reais nem segredos no repo.

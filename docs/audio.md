# Core Audio в Launchy Preview

`WindowsAudio` использует Core Audio в сеансе текущего пользователя. Выходы (`eRender`) и входы (`eCapture`) перечисляются раздельно, с фильтром `DEVICE_STATE_ACTIVE`. Пустой успешный список означает, что в этом направлении нет активных устройств. Ошибка COM или службы возвращается отдельно, с HRESULT.

Источники Microsoft: [`IMMDeviceEnumerator`](https://learn.microsoft.com/en-us/windows/win32/api/mmdeviceapi/nn-mmdeviceapi-immdeviceenumerator), [`EnumAudioEndpoints`](https://learn.microsoft.com/en-us/windows/win32/api/mmdeviceapi/nf-mmdeviceapi-immdeviceenumerator-enumaudioendpoints), [`GetDefaultAudioEndpoint`](https://learn.microsoft.com/en-us/windows/win32/api/mmdeviceapi/nf-mmdeviceapi-immdeviceenumerator-getdefaultaudioendpoint), [`PKEY_Device_FriendlyName`](https://learn.microsoft.com/en-us/windows/win32/coreaudio/pkey-device-friendlyname), [роли устройств](https://learn.microsoft.com/en-us/windows/win32/coreaudio/device-roles) и [Endpoint ID Strings](https://learn.microsoft.com/en-us/windows/win32/coreaudio/endpoint-id-strings).

Friendly name — подпись, Endpoint ID — непрозрачная строка. Одинаковые имена могут соответствовать разным ID; адаптер сравнивает ID целиком, с учётом регистра, без нормализации или поиска похожих имён. Перед действием он снова перечисляет активные устройства выбранного направления. Отсутствующий ID даёт `DeviceUnavailable`; сохранённая подпись остаётся в профиле до явной замены. Для Shutdown устройство указывается отдельно. Приложения с явно выбранным устройством, собственной маршрутизацией или уже открытым потоком могут игнорировать смену системного default.

## ABI записи

Microsoft не поддерживает `IPolicyConfig` как публичный API (см. [windows-rs #1355](https://github.com/microsoft/windows-rs/issues/1355)). `windows` 0.62.2 используется для документированных вызовов и базовых типов COM. Для записи в `crates/launchy-windows/src/audio/com/policy.rs` определён только нужный метод под конкретный IID.

Сверены независимые объявления [EarTrumpet `IPolicyConfigWin7`](https://github.com/File-New-Project/EarTrumpet/blob/cbb786862c25755b5fbbde574dd2423494583a8f/EarTrumpet/Interop/MMDeviceAPI/IPolicyConfig.cs) и [его `PolicyConfigClient`](https://github.com/File-New-Project/EarTrumpet/blob/cbb786862c25755b5fbbde574dd2423494583a8f/EarTrumpet/Interop/MMDeviceAPI/PolicyConfigClient.cs), а также [AudioDeviceCmdlets `IPolicyConfig`](https://github.com/frgnca/AudioDeviceCmdlets/blob/26d08d30e9d804c016c994117f9b038b7d50da95/SOURCE/IPolicyConfig.cs) и [его `PolicyConfigClient`](https://github.com/frgnca/AudioDeviceCmdlets/blob/26d08d30e9d804c016c994117f9b038b7d50da95/SOURCE/PolicyConfigClient.cs). У [EarTrumpet](https://github.com/File-New-Project/EarTrumpet/blob/cbb786862c25755b5fbbde574dd2423494583a8f/LICENSE) лицензия MIT с исключениями для перечисленных организаций; у [AudioDeviceCmdlets](https://github.com/frgnca/AudioDeviceCmdlets/blob/26d08d30e9d804c016c994117f9b038b7d50da95/LICENSE) — MIT. Оба используются как источники сведений об ABI, без зависимости от их кода. Публичные cmdlet-операции имеют свою политику роли `eCommunications`, поэтому Launchy вызывает только проверяемый низкоуровневый метод для одной роли.

| Поле | Windows 11 x64 |
| --- | --- |
| CLSID класса | `870AF99C-171D-4F9E-AF0D-E63DF40C2BC9` |
| IID интерфейса | `F8679F50-850A-41CF-9C72-430F290290C8` |
| Активация | `CoCreateInstance`, `CLSCTX_INPROC_SERVER`, точный IID |
| Vtable, индексы с нуля | 0–2: `QueryInterface`, `AddRef`, `Release`; 3–12: `GetMixFormat`, `GetDeviceFormat`, `ResetDeviceFormat`, `SetDeviceFormat`, `GetProcessingPeriod`, `SetProcessingPeriod`, `GetShareMode`, `SetShareMode`, `GetPropertyValue`, `SetPropertyValue`; 13: `SetDefaultEndpoint`; 14: `SetEndpointVisibility` |
| Метод записи | `HRESULT SetDefaultEndpoint(this, LPCWSTR endpointId, ERole role)`, `extern "system"`; `LPCWSTR` — UTF-16 с завершающим нулём, `ERole` — 32-битное значение |
| Роли | `eConsole = 0`, `eMultimedia = 1`, `eCommunications = 2`. Последняя исключена из типа роли, разрешённой производственным алгоритмом записи. Направление задаётся самим ID; перед записью он проверяется в списке нужного направления. |

`IPolicyConfigVista` из обсуждения windows-rs имеет другой IID и раскладку методов; его vtable, а также варианты отдельных выпусков Windows 10, этот адаптер не использует. Точный IID и проверка смещения защищают от подстановки другой известной раскладки, но успешная активация не подтверждает поведение метода записи на конкретной сборке Windows. При отсутствии класса/интерфейса, `E_NOTIMPL` и эквивалентных ошибках Win32 адаптер возвращает `Unsupported`.

Каждый вызов выполняется на рабочем потоке в MTA COM. `S_OK` и `S_FALSE` от `CoInitializeEx` уравновешиваются `CoUninitialize` на том же потоке после освобождения интерфейсов. Результат `GetId` и строка из `PropVariantToStringAlloc` освобождаются через `CoTaskMemFree`; `PROPVARIANT` из `GetValue` — через `PropVariantClear`. Интерфейсы не передаются клиентам.

Алгоритм читает обе обычные роли, записывает только несовпадающие в порядке Console → Multimedia и сверяет обе после записи. Десять интервалов по 50 мс ограничивают дополнительное ожидание (сами синхронные вызовы COM имеют собственную задержку). `E_NOTFOUND`/`HRESULT_FROM_WIN32(ERROR_NOT_FOUND)` при чтении роли означает отсутствие default; прочие ошибки чтения не считаются отсутствием. `AudioPartial` сообщает, какие записи Windows приняла и что не удалось записать или подтвердить. Изменение двух ролей не атомарно и может пересечься со сменой устройств в Windows; Launchy автоматически не восстанавливает прежние defaults.

## Проверки

- **A1:** `cargo test --locked -p launchy-windows --lib a1_`. Восемь переносимых тестов проверяют фиктивные устройства и точный журнал чтений/записей, включая отсутствие записей при уже удовлетворённом действии.
- **A2:** на Windows `cargo test --locked -p launchy-windows --lib a2_enumerates -- --nocapture`. Оба направления должны успешно перечислиться (нулевое число устройств допустимо), policy-интерфейс должен активироваться. Записи не производятся. HRESULT известных сбоев службы/RPC проверяются как `AudioService`; тест сообщает `A2 BLOCKED`, и его нужно повторить на Windows с доступной службой. Прочий HRESULT при пробе — `A2 FAIL`. Кросс-проверка типов `cargo check --locked --target x86_64-pc-windows-msvc -p launchy-windows --all-targets` прошла; активация COM и доступность API на Windows runner ещё не проверены.
- **A3 — `SKIP: hardware`:** отдельный игнорируемый тест для выделенного интерактивного Windows 11 x64 ПК. Нужны минимум два активных выхода и два активных входа, рабочие defaults всех шести пар. Shutdown задаёт исходное устройство Console для обеих обычных ролей каждого направления; тестовая оснастка затем восстанавливает каждую из шести ролей по отдельности. При запросе теста отключите только указанный выход (например, через параметры звука), затем верните его в течение 60 секунд. Оснастка проверяет шесть пар до и после операций, повтор с `AlreadySatisfied`, `DeviceUnavailable` после отключения и явно заданный Shutdown через исполнитель. Начальные defaults восстанавливаются оснасткой, в том числе при панике с раскруткой стека; если принудительно прервать процесс, их нужно восстановить вручную. Тест проверяет системные defaults на реальном оборудовании; перенаправление потока стороннего приложения проверяется отдельно.

```powershell
$env:LAUNCHY_TEST_AUDIO_HARDWARE = '1'
cargo test --locked -p launchy-windows --lib a3_hardware -- --ignored --nocapture
Remove-Item Env:LAUNCHY_TEST_AUDIO_HARDWARE
```

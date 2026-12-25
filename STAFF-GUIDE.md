# ESP Tracker desktop app - Staff guide (Windows)

## 1. Install
1. Office team se `ESP Tracker ..._x64-setup.exe` file lo (WhatsApp ya pen drive se; sirf unse jo company ne di ho).
2. File par double-click karo.
3. SmartScreen aaye to neeche step 2 dekho.
   **File check:** office team ek SHA-256 (lamba code) file se alag raaste se bhejegi (call, office chat ya zubaani; installer wale folder ya email mein nahi). PowerShell mein ye chalao aur code se milao: `Get-FileHash "C:\path\ESP Tracker_x.y.z_x64-setup.exe" -Algorithm SHA256`. Code na mile to file run mat karo, office team ko batao.
4. Install apne aap ho jata hai (admin password nahi chahiye). Desktop aur Start menu mein **ESP Tracker** icon aa jata hai.

## 2. SmartScreen: "Windows protected your PC"
App par abhi company ka code-signing certificate nahi hai, isliye Windows pehli baar warning dikhata hai. Ye normal hai agar file humne di hai.
1. Blue screen par **More info** click karo.
2. Neeche **Run anyway** button aayega, use click karo.
3. Agar file kisi aur jagah se mili hai, to Run mat karo; pehle office team ko batao.

## 3. Login
1. **ESP Tracker** icon kholo. Logo ke saath "Connecting securely..." 2-3 second dikhega.
2. Login screen par apna office email daalo, **Send me a code** dabao.
3. Email mein 6-digit PIN aayega; PIN yahin daalo. App khul jayegi.
4. **App ka password aur code har baar poochha jayega.** Email PIN 24 ghante tak dobara nahi aati (section 6b dekho); shared Windows login par PIN har baar aati hai, bas app band karke dobara kholo.
Is app mein address bar nahi hai; ye sirf ESP Tracker kholta hai. Koi dusra link click karoge to wo aapke normal browser mein khulega.

5. **Pehli baar (aur update ke baad pehle launch par)** app aapka **office email** maangegi. Ek hi valid email likho aur Save dabao. Dobara nahi poochegi. Email badalna ho to app mein **Ctrl+Shift+E** dabao.

**Shared PC par:** kaam khatam hone par app ke andar **Log out** zaroor karo **aur app band karo (X)**, taaki agla banda aapke account se na khule. Login sirf **email PIN** se hota hai (Google se sign-in is app mein kaam nahi karta).

## 4. Print (quote PDF)
- Quote kholo aur **Ctrl+P** dabao, ya app ka Print button use karo.
- Print window aayegi: printer chuno, **Print**.
- Agar PDF download hoti hai, wo apne aap PDF viewer mein khul jayegi; wahan se Print karo.

## 5. Internet nahi ho to
"Connection Problem" screen aayegi ("Please be patient. Reconnect shortly"). Connection wapas aate hi app khud reload hogi, ya **Retry** dabao.

## 6. Update
Naya version aane par app start hote hi khud update ho kar dobara khul jati hai. Kuch karna nahi hai.

## 6b. PIN har baar nahi aayegi (0.2.4)
Ek baar PIN daalne ke baad 24 ghante tak app dobara kholne par (aur Log out ke baad "Sign in again" dabane par bhi) Cloudflare PIN nahi poochega. App ka password aur code har baar poochha jayega. 24 ghante baad PIN phir aayegi.
**Shared Windows login par** (ek hi Windows user se kai log kaam karte hain): office admin keep-session band kar de. Kaam khatam hone par **Log out karo aur app band karo (X)**. App dobara kholne par PIN poochhi jayegi. Sirf Log out karne se PIN dobara nahi aati.
**PC kho jaye ya chori ho jaye:** turant Naeem sir ko batao. Woh Access dashboard mein us user ke sessions revoke karte hain aur app ka password aur 2FA reset karte hain.

## 7. Agar app mein login nahi chal raha
Office team ko batao aur fix aane tak wait karo.

## Help
Problem ho to screen ka photo le kar office team ko bhejo. Apna PIN kisi ko mat batao.
